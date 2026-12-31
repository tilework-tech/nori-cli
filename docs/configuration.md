# Configuration reference

This page lists every key in the Nori CLI configuration file, with its type,
default, and effect, and the order in which settings combine. Terms follow
`GLOSSARY.md`.

Facts owned elsewhere:

- Agents, adapters, `[[agents]]`, `[acp_adapters]`, `default_models`:
  [agents.md](agents.md)
- `[auth.<agent>]`, `[[token_providers]]`, `agent_token_providers`:
  [auth.md](auth.md)
- What `approval_policy` and the permission modes do:
  [permissions.md](permissions.md)
- How `[mcp_servers]` reach agents, and MCP OAuth: [mcp.md](mcp.md)
- `[host]` keys on the managed wire:
  `nori-monorepo: docs/specs/nori-cli/host-contract.md`
- Command-line flags and environment variables: [commands.md](commands.md)

## The file

- Path: `$NORI_HOME/config.toml`. `NORI_HOME` defaults to `~/.nori/cli`.
- Format: TOML.
- A missing or empty file means "all defaults".
- A file that does not parse stops every command that loads configuration.
- Unknown keys are ignored, except inside tables that reject unknown fields:
  `[host]`, `[host.dedicated_roots]`, `[acp_adapters.<slug>]`,
  `[agent_picker]`, `[auth.<agent>]`, and `[[token_providers]]`.
- These keys are errors:

| Key | Error |
|---|---|
| `profile`, `profiles` | Codex configuration profiles are not supported. Use Nori skillsets. |
| `model` | Use `agent`. |
| `[mcp_servers.nori-client]` | The name `nori-client` is reserved for Nori's own MCP server. |

Nori edits this file itself (see [Keys Nori writes](#keys-nori-writes)). An
edit keeps comments and formatting, holds a lock on
`$NORI_HOME/.config.toml.lock`, and replaces the file atomically. A new file
gets mode `0600`; an existing file keeps its mode.

## Precedence

From lowest to highest:

1. Built-in defaults.
2. `config.toml`.
3. `-c key=value` overrides, in command-line order. Overrides before the
   subcommand come first, so overrides after it win.
4. Folder settings from `[projects."<path>"]`, for the keys this table
   supports (see [projects](#projectspath)). A `-c tui.<key>` or
   `-c approval_policy` override beats the folder setting for the same key.
5. Command-line flags: `--agent`, `--agent-command`, `--yolo`, `--cd`,
   `--add-dir`. These beat the file and `-c`.

`NORI_ACP_COMMAND_<SLUG>` beats `[acp_adapters.<slug>]` (see
[agents.md](agents.md)). There are no configuration profiles.

A running background host uses the configuration it started with. A client
that brings its own `-c`, `--add-dir`, `--agent`, `--agent-command`, or
`--yolo` gets a private host instead (see [commands.md](commands.md#nori-exec)).

### Command-line overrides

`-c key=value` (or `--config key=value`) sets one key for this run.

- `key` is a dotted path, such as `tui.animations` or
  `mcp_servers.docs.enabled`. Missing tables are created. A value that is not
  a table is replaced by one when the path goes through it.
- The text is split at the first `=`. Both sides are trimmed.
- `value` is parsed as TOML. When that fails, it is a string, with
  surrounding quotes removed. So `-c agent=codex` works without quotes.
- A later override of a whole table (`-c tui={...}`) replaces earlier
  overrides inside it.
- Overrides are not saved.

### Folder trust

`[projects."<path>"]` is chosen for the session folder like this:

1. The entry whose key equals the canonical session folder.
2. Otherwise, the entry for the folder's Git project root.
3. Otherwise, no entry.

The folder's `approval_policy` beats the top-level one. When neither is set,
`trust_level = "untrusted"` makes the default `untrusted`; `trusted` or no
entry makes it `on-request`.

The TUI shows the trust prompt when the folder has no `trust_level` and none
of `approval_policy`, `sandbox_mode`, or `[sandbox_workspace_write]` is set
(in the file, by `-c`, or by `--yolo`). On native Windows it shows the prompt
only when the experimental Windows sandbox is on and available. The answer is
saved for the Git project root, or for the folder outside Git.

## Top-level keys

| Key | Type | Default | Effect |
|---|---|---|---|
| `agent` | string | `"claude-code"` | Agent for new sessions. The TUI saves the agent you pick here. `--agent` overrides it for one run. |
| `approval_policy` | `"untrusted"`, `"on-failure"`, `"on-request"`, `"never"` | from [folder trust](#folder-trust) | Who answers permission requests. `untrusted` is the `ask` mode, `on-failure` and `on-request` are `agent`, `never` is `approve-all`. See [permissions.md](permissions.md). |
| `sandbox_mode` | `"read-only"`, `"workspace-write"`, `"danger-full-access"` | `"workspace-write"` | **Not enforced yet.** Agent tools do not run in a Nori sandbox. Today it affects only the TUI: what `/approvals` and the status show, the trust prompt, and `--add-dir` (rejected under `read-only`). `nori sandbox` sets its own mode. Per-agent sandboxing is being built (nori-monorepo PR #263). |
| `sandbox_workspace_write` | table | see below | **Not enforced yet.** Settings for `workspace-write`. Used by `nori sandbox`. |
| `shell_environment_policy` | table | see below | Environment for commands run by `nori sandbox`. No effect on agents. |
| `history_persistence` | `"save-all"`, `"none"` | `"save-all"` | `none` stops writes to `$NORI_HOME/history.jsonl`. |
| `browser_profile` | `"throwaway"`, `"persistent"`, `"system"` | `"throwaway"` | Chrome profile for `/browser`: a temporary profile deleted on exit; `$NORI_HOME/browser-profile`; or your own Chrome profile with its logins. |
| `notify` | array of strings | unset | Notification command. Nori runs it with the notification JSON as the last argument and does not wait. An empty array turns notifications off. Unset: desktop notifications when `[tui] os_notifications` is enabled. |
| `check_for_update_on_startup` | boolean | `true` | Check GitHub for a newer release at most every 20 hours. |
| `disable_paste_burst` | boolean | `false` | Turn off burst-paste detection in the prompt box. |
| `default_models` | table: agent slug to model | empty | Model for new sessions of each agent. See [agents.md](agents.md). |
| `agents` | array of tables | empty | Custom agents. See [`[[agents]]`](#agents). |
| `acp_adapters` | table | empty | Adapter launch overrides. See [`[acp_adapters.<slug>]`](#acp_adaptersslug). |
| `agent_picker` | table | empty | Which agents `/agent` lists. See [`[agent_picker]`](#agent_picker). |
| `auth` | table | empty | Per-agent login choice. See [`[auth.<agent>]`](#authagent). |
| `token_providers` | array of tables | empty | Named API connections. See [`[[token_providers]]`](#token_providers). |
| `agent_token_providers` | table: agent slug to provider name | empty | Binds an agent to a token provider. Keys must be canonical agent slugs. An unknown provider name is an error. |
| `mcp_servers` | table | empty | MCP servers. See [`[mcp_servers.<name>]`](#mcp_serversname). |
| `hooks` | table | empty | Lifecycle scripts. See [`[hooks]`](#hooks). |
| `tui` | table | | See [`[tui]`](#tui). |
| `projects` | table | empty | Folder settings. See [`[projects."<path>"]`](#projectspath). |
| `host` | table | | See [`[host]`](#host). |
| `acp_proxy` | table | | See [`[acp_proxy]`](#acp_proxy). |
| `cloud` | table | | See [`[cloud]`](#cloud). |
| `features` | table | | See [`[features]`](#features). |
| `notice` | table | | See [`[notice]`](#notice). |
| `cli` | table | | See [`[cli]`](#cli). |

### `[sandbox_workspace_write]`

**Not enforced yet** for agents (see `sandbox_mode`).

| Key | Type | Default | Effect |
|---|---|---|---|
| `writable_roots` | array of paths | `[]` | Extra writable folders. `--add-dir` adds to this list. |
| `network_access` | boolean | `false` | Allow network access. |
| `exclude_tmpdir_env_var` | boolean | `false` | Do not make `$TMPDIR` writable. |
| `exclude_slash_tmp` | boolean | `false` | Do not make `/tmp` writable. |

### `[shell_environment_policy]`

Applies only to `nori sandbox`.

| Key | Type | Default | Effect |
|---|---|---|---|
| `inherit` | `"core"`, `"all"`, `"none"` | `"all"` | Which variables to start from. |
| `ignore_default_excludes` | boolean | `false` | Keep variables the default filter removes. |
| `exclude` | array of patterns | `[]` | Remove matching names. Patterns use `*` and `?` and ignore case. |
| `set` | table: name to value | `{}` | Set these variables. |
| `include_only` | array of patterns | `[]` | When not empty, keep only matching names. |
| `experimental_use_profile` | boolean | `false` | **No effect.** Parsed but never read. |

## `[tui]`

| Key | Type | Default | Effect |
|---|---|---|---|
| `animations` | boolean | `true` | Shimmer effects, spinners, and Jiro's face on the startup welcome header. When `false`, the header shows the static wordmark at once. |
| `branding` | boolean | `true` | Nori branding on the welcome and goodbye cards. When `false`, the welcome card and `/status` are titled with the agent's name, with no face or wordmark, and the goodbye card reads `Session ended`. The prompt marker `〉` and the ACP client name do not change. See [tui.md](tui.md#start-the-tui). |
| `loading_message` | string | unset | Text shown above the prompt while an agent starts, in place of `Preparing {name}…`. Use `"""` for several lines. An agent's own [`loading_message`](#agents) beats it; an empty value is ignored. |
| `resize_reflow` | boolean | `true` | Rebuild scrollback when the terminal width changes, when a resize ends at the size it began, or when the size changes several times in quick succession. Rebuilding also clears what the terminal's scrollback held before Nori started. |
| `terminal_notifications` | `"enabled"`, `"disabled"` | `"enabled"` | Terminal notifications (OSC 9). |
| `os_notifications` | `"enabled"`, `"disabled"` | `"enabled"` | Desktop notifications. |
| `program_status` | boolean | `true` | Report the foreground session's status to the terminal (OSC 7501). Terminals without support ignore it. Set `false` to turn it off. See [tui.md](tui.md#terminal-status). |
| `program_status_approval_titles` | boolean | `false` | Put the real approval title in a blocked status report instead of "Approval needed". Titles can contain command text that terminals may show in tab tooltips and notifications. |
| `notify_after_idle` | `"5s"`, `"10s"`, `"30s"`, `"60s"`, `"disabled"` | `"5s"` | Idle time before a notification. |
| `vertical_footer` | boolean | `false` | Stack footer segments vertically. |
| `vim_mode` | `"newline"`, `"submit"`, `"always_submit"`, `"off"`, or boolean | `"off"` | Vim keys in the prompt box and what Enter does. `newline`: Enter adds a line in INSERT, submits in NORMAL. `submit`: the reverse. `always_submit`: Enter submits in both. `true` means `submit`, `false` means `off`. |
| `script_timeout` | string | `"30s"` | Time limit for hook scripts and custom prompt scripts. `<n>s`, `<n>m`, or `<n>` seconds. A value that does not parse means 30 seconds. |
| `loop_count` | integer | unset | Run the first prompt this many times, each in a fresh session. Unset: off. |
| `max_sessions` | integer | `8` | Most sessions running at once in the TUI and in a local `nori host`. Values below 1 mean 1. |
| `auto_worktree` | `"automatic"`, `"ask"`, `"off"`, or boolean | `"off"` | Create a Git worktree under `<repo>/.worktrees/` when the TUI starts. `true` means `automatic`. Not used by `nori cloud`. |
| `skillset_per_session` | boolean | `false` | Give each session its own skillset. |
| `file_manager` | `"vifm"`, `"ranger"`, `"lf"`, `"nnn"` | unset | File manager for `/browse`. |
| `tool_output` | `"compact"`, `"full"` | `"full"` | Inline tool calls: one line each, or in full. The transcript view always shows them in full. A folder setting beats this key. |
| `tool_output_max_lines` | integer | unset | Most lines of tool output shown inline; head and tail stay. 0 or less shows everything. A folder setting beats this key. |
| `pinned_plan_drawer` | boolean | `false` | Show plan updates in a drawer instead of history cells. |
| `thoughts_in_history` | boolean | `true` | Stream [agent thoughts](tui.md#agent-thoughts) in expanded blocks and show them in replayed history. With `false`, only the working indicator shows a live summary. |
| `custom_working_messages` | boolean | `true` | Rotate messages while the agent works. |
| `custom_working_message_list` | array of strings | `[]` | Messages to rotate. Empty: the built-in list. |
| `hotkeys` | table | | See [`[tui.hotkeys]`](#tuihotkeys). |
| `footer_segments` | table | | See [`[tui.footer_segments]`](#tuifooter_segments). |
| `footer_layout` | table | | See [`[tui.footer_layout]`](#tuifooter_layout). |

### `[tui.hotkeys]`

A binding is `[modifier+]key`: modifier `ctrl`, `alt`, or `shift`; key a
character, `enter`, `esc`, `f1` to `f12`, and similar names. Bindings are
lowercased. `"none"` unbinds the action.

| Key | Default | Action |
|---|---|---|
| `open_transcript` | `ctrl+t` | Open the transcript pager |
| `open_editor` | `ctrl+g` | Compose in an external editor |
| `move_backward_char` | `ctrl+b` | Cursor one character back |
| `move_forward_char` | `ctrl+f` | Cursor one character forward |
| `move_beginning_of_line` | `ctrl+a` | Cursor to line start |
| `move_end_of_line` | `ctrl+e` | Cursor to line end |
| `move_backward_word` | `alt+b` | Cursor one word back |
| `move_forward_word` | `alt+f` | Cursor one word forward |
| `delete_backward_char` | `ctrl+h` | Delete one character back |
| `delete_forward_char` | `ctrl+d` | Delete one character forward |
| `delete_backward_word` | `ctrl+w` | Delete one word back |
| `kill_to_end_of_line` | `ctrl+k` | Cut to line end |
| `kill_to_beginning_of_line` | `ctrl+u` | Cut to line start |
| `yank` | `ctrl+y` | Paste cut text |
| `history_search` | `ctrl+r` | Search prompt history |
| `toggle_plan_drawer` | `alt+p` | Collapse or expand the plan drawer |
| `previous_session` | `alt+,` | Previous session |
| `next_session` | `alt+.` | Next session |
| `next_waiting_session` | `alt+down` | Next session waiting on you (empty prompt only) |
| `open_session_list` | `alt+s` | Open the session list |
| `parent_session` | `alt+up` | From a delegated child to its parent session |
| `toggle_screen` | `ctrl+l` | Switch between the inline and the full-screen view |

### `[tui.footer_segments]`

Each key is a boolean that shows or hides one segment.

| Key | Default | Shows |
|---|---|---|
| `prompt_summary` | `false` | Task summary |
| `session_title` | `false` | Title the agent gave the session |
| `vim_mode` | `true` | `NORMAL` or `INSERT`, only when vim mode is on |
| `git_branch` | `true` | Git branch |
| `worktree_name` | `true` | Worktree name |
| `git_stats` | `false` | Lines added and removed |
| `context` | `true` | Context window use, such as `27% / 128k` |
| `context_used_percent` | `false` | Context used, percent |
| `context_remaining_percent` | `false` | Context left, percent |
| `context_used_tokens` | `false` | Context used, tokens |
| `context_remaining_tokens` | `false` | Context left, tokens |
| `context_window_tokens` | `false` | Context window size |
| `approval_mode` | `false` | Permission mode |
| `skillset` | `false` | Active skillset |
| `nori_version` | `false` | Skillset version |
| `token_usage` | `false` | Total tokens used |
| `mode_indicator` | `true` | Agent mode, such as `[ Plan ]` |
| `cloud_session` | `true` | Cloud session name, only in `nori cloud` |
| `composer_hints` | `true` | Keys that work in the composer now, such as `/ commands · ? help` |

### `[tui.footer_layout]`

Each key is a placement. Its value is a list of items. An item is a segment
key from the table above, or `{ format = "..." }`. A format is text with
`{segment_key}` placeholders; `{{` and `}}` are literal braces. An unknown
segment or a malformed format is a load error. Listing a segment in one
placement removes it from the others.

| Key | Default |
|---|---|
| `footer_left` | `composer_hints`, `cloud_session`, `prompt_summary`, `session_title`, `vim_mode`, `git_stats`, `context_used_percent`, `context_remaining_percent`, `context_used_tokens`, `context_remaining_tokens`, `context_window_tokens`, `approval_mode`, `skillset`, `nori_version`, `token_usage` |
| `footer_right` | `git_branch`, `worktree_name`, `context` |
| `textarea_top_left` | empty |
| `textarea_top_right` | `mode_indicator` |
| `textarea_bottom_left` | empty |
| `textarea_bottom_right` | empty |

A segment renders only when `[tui.footer_segments]` enables it. The one
exception is `approval_mode`, which always shows Ask and Approve all.

When `composer_hints` is first in `footer_left`, the hints render directly
under the prompt, before the attach status line; in any other position it is
an ordinary segment. On a narrow row, hints drop first, from the end. While
hints show, the prompt shows no placeholder tip. To turn them off, set
`composer_hints = false` or give a `footer_left` that leaves it out.

## `[projects."<path>"]`

One table per folder. `<path>` is an absolute path. Selection rules:
[Folder trust](#folder-trust).

| Key | Type | Default | Effect |
|---|---|---|---|
| `trust_level` | `"trusted"`, `"untrusted"` | unset | Default `approval_policy` for the folder. |
| `approval_policy` | as the top-level `approval_policy` | unset | Beats the top-level `approval_policy`. |
| `tool_output` | `"compact"`, `"full"` | unset | Beats `[tui] tool_output`. |
| `tool_output_max_lines` | integer | unset | Beats `[tui] tool_output_max_lines`. |

## `[host]`

Unknown keys are errors. Keys marked **managed** apply only when
`managed = true`; their meaning is in
`nori-monorepo: docs/specs/nori-cli/host-contract.md`.

| Key | Type | Default | Effect |
|---|---|---|---|
| `managed` | boolean | `false` | Run `nori host` as a managed host. |
| `default_mode` | `"ask"`, `"agent"`, `"approve-all"` | unset | Permission mode for sessions clients start with ACP `session/new`. Unset: each folder's `approval_policy`. |
| `max_clients` | integer | `16` | Clients the background host serves at once. Values below 1 mean 1. |
| `max_sessions` | integer | `8` | **Managed.** Most managed launches at once. Must be positive. The local host uses `[tui] max_sessions`. |
| `side_sessions` | boolean | `false` | **Managed.** Allow side sessions. |
| `side_confinement` | `"none"`, `"preferred"`, `"required"` | `"none"` | **Managed.** `none` starts rebuilt side sessions unconfined in the adapter's normal mode. `preferred` uses the OS read-only launch and restrictive mode when the machine supports it, else starts unconfined. `required` refuses unconfined side sessions. |
| `bindings_root` | path | `$NORI_HOME/hosted-sessions` | **Managed.** Root folder of shared-layout launches. Must exist. Cannot be combined with `dedicated_roots`. |
| `dedicated_roots` | table | unset | **Managed.** One fixed launch. Required by `nori host --stdio --launch`. |

### `[host.dedicated_roots]`

Unknown keys are errors. All keys are required.

| Key | Type | Effect |
|---|---|---|
| `binding_id` | string | The one binding this host serves. |
| `cwd` | absolute path | Session folder. Must exist. |
| `home` | absolute path | Home folder for the agent. Must exist. |

## `[mcp_servers.<name>]`

One table per MCP server. Nori forwards enabled servers to each agent; see
[mcp.md](mcp.md). A server is stdio when it has `command`, HTTP when it has
`url`. A table with neither, or with keys of the other transport, is a load
error.

| Key | Transport | Type | Default | Effect |
|---|---|---|---|---|
| `enabled` | both | boolean | `true` | `false` stops forwarding the server. |
| `command` | stdio | string | required | Program to run. |
| `args` | stdio | array of strings | `[]` | Arguments. |
| `env` | stdio | table | unset | Variables to set. |
| `env_vars` | stdio | array of strings | `[]` | Variables copied from Nori's environment. Missing ones are skipped with a log warning. |
| `url` | HTTP | string | required | Streamable HTTP endpoint. |
| `bearer_token_env_var` | HTTP | string | unset | Variable that holds a bearer token for `Authorization`. When unset or missing, Nori uses stored MCP OAuth tokens. |
| `http_headers` | HTTP | table | unset | Static headers. |
| `env_http_headers` | HTTP | table: header to variable | unset | Headers whose values come from variables. |
| `client_id` | HTTP | string | unset | OAuth client ID for `/mcp` sign-in. |
| `client_secret_env_var` | HTTP | string | unset | Variable that holds the OAuth client secret. |
| `startup_timeout_sec` | both | number | unset | **No effect.** ACP has no field for it. |
| `startup_timeout_ms` | both | integer | unset | **No effect.** Alias of `startup_timeout_sec` in milliseconds. |
| `tool_timeout_sec` | both | number | unset | **No effect.** |
| `enabled_tools` | both | array of strings | unset | **No effect.** |
| `disabled_tools` | both | array of strings | unset | **No effect.** |

`bearer_token` (a literal token) is an error for both transports.

## `[hooks]`

Each key is a list of script paths. A leading `~/` expands to the home
folder. Scripts run in list order, each limited by `[tui] script_timeout`.
The interpreter follows the extension: `.sh` runs with `bash`, `.py` with
`python3`, `.js` with `node`; other files run directly. Keys starting with
`async_` start their scripts without waiting. Other scripts pause the
session until they finish: it handles nothing more from the agent, and a
cancel waits too.

| Key | Runs |
|---|---|
| `session_start`, `async_session_start` | When a session starts |
| `session_end`, `async_session_end` | When a session ends |
| `pre_user_prompt`, `async_pre_user_prompt` | Before a prompt you send goes to the agent |
| `post_user_prompt`, `async_post_user_prompt` | Right after that prompt goes to the agent, before its answer |
| `pre_agent_response`, `async_pre_agent_response` | When the turn's first agent text arrives |
| `pre_tool_call`, `async_pre_tool_call` | The first time a turn sees a tool call |
| `post_tool_call`, `async_post_tool_call` | When that tool call completes or fails |
| `post_agent_response`, `async_post_agent_response` | After the agent finishes its answer |

- The turn hooks run for prompts you send. Goal continuations run all of
  them except `pre_user_prompt` and `post_user_prompt`. Loading a session,
  compaction, and agent updates outside a prompt run none.
- `pre_agent_response` and the tool hooks follow the agent: text and tool
  calls run their hooks in the order the agent sends them. A turn with no
  text runs no `pre_agent_response`.
- The hooks run as the session handles each update, which may be after the
  update is shown.
- `pre_tool_call` only observes. In ACP the agent runs its own tools, so the
  tool may already be running or done, and the hook cannot block or change
  it. To block a tool, use the agent's own hooks (for example Claude Code's
  `PreToolUse`). A tool call can first appear in a permission request.
- `post_tool_call` runs once for each tool call that ran `pre_tool_call`.
  When you cancel a turn, no hooks run until the turn ends; then each tool
  call without `post_tool_call` gets one, with the status the agent reported
  or `cancelled`. A tool call the agent leaves unfinished in a turn that
  was not cancelled gets none.

Each script runs in the session's folder and gets these variables:

| Variable | Value |
|---|---|
| `NORI_HOOK_EVENT` | The key without `async_`, such as `session_start` |
| `NORI_HOOK_CONVERSATION_ID` | Nori's ID for the conversation; its transcript, when one is kept, has this ID |
| `NORI_HOOK_ACP_SESSION_ID` | The agent's own ACP session ID |
| `NORI_HOOK_CWD` | The session's folder |
| `NORI_HOOK_PROMPT_TEXT` | `pre_user_prompt`, `post_user_prompt`: the prompt |
| `NORI_HOOK_RESPONSE_TEXT` | `post_agent_response`: the agent's answer |
| `NORI_HOOK_TOOL_CALL_ID` | `pre_tool_call`, `post_tool_call`: the agent's ID for the tool call |
| `NORI_HOOK_TOOL_NAME` | `pre_tool_call`, `post_tool_call`: the tool call's title, as far as the agent has sent it |
| `NORI_HOOK_TOOL_KIND` | `pre_tool_call`, `post_tool_call`: the ACP kind, such as `read`, `execute`, or `other` |
| `NORI_HOOK_TOOL_ARGS` | `pre_tool_call`, `post_tool_call`: the raw input, as JSON |
| `NORI_HOOK_TOOL_STATUS` | `post_tool_call`: `completed`, `failed`, or `cancelled` |
| `NORI_HOOK_TOOL_OUTPUT` | `post_tool_call`: the raw output, as JSON |

A variable the session does not know yet, such as an ACP session ID the agent
has not reported or a tool title or input the agent did not send, is left
unset rather than empty.
Several sessions in one `nori host` each give their hooks their own values.

Each stdout line is routed by its prefix:

| Prefix | Effect |
|---|---|
| `::output::` | Text in the TUI |
| `::output-warn::` | Warning in the TUI |
| `::output-error::` | Error in the TUI |
| `::context::` | Added before the next prompt to the agent, from any event but `session_end` |
| none | Written to the log |

## `[acp_proxy]`

| Key | Type | Default | Effect |
|---|---|---|---|
| `enabled` | boolean | `false` | Record raw ACP messages to `$NORI_HOME/acp-wire/`. See [storage.md](storage.md). |

## `[cloud]`

| Key | Type | Default | Effect |
|---|---|---|---|
| `broker_url` | string | unset | Passed to `nori-handroll` as `NORI_BROKER_URL` by `nori cloud`. Handroll decides whether it wins over its own settings. |

## `[features]`

| Key | Type | Default | Effect |
|---|---|---|---|
| `skillsets_v2` | boolean | `false` | The skillset picker and footer use the skillsets v2 CLI (list, layer, unlayer). |
| `enable_experimental_windows_sandbox` | boolean | `false` | Windows only. Turn on the experimental Windows sandbox. |

## `[notice]`

Nori sets these when you dismiss a warning or finish a one-time migration.

| Key | Type | Default | Effect |
|---|---|---|---|
| `hide_full_access_warning` | boolean | unset | Hide the full-access warning. |
| `hide_world_writable_warning` | boolean | unset | Hide the world-writable folder warning. |
| `approval_presets_migrated` | boolean | unset | Records that `nori` moved a retired `/approvals` preset pair to `[host] default_mode`. |

## `[cli]`

| Key | Type | Default | Effect |
|---|---|---|---|
| `first_launch_complete` | boolean | unset | Written when first-launch onboarding ends. **No effect:** Nori treats a launch as the first when `config.toml` does not exist. |

## `[auth.<agent>]`

`<agent>` is a canonical agent slug. Unknown keys are errors. Behaviour:
[auth.md](auth.md).

| Key | Type | Default | Effect |
|---|---|---|---|
| `prefer_api_key` | boolean | `false` | Pass the saved API key to the agent at launch. |
| `api_billing_confirmed` | boolean | `false` | The billing warning was accepted. |

## `[[token_providers]]`

One table per named API connection. Unknown keys are errors. All keys are
required. Behaviour: [auth.md](auth.md).

| Key | Type | Effect |
|---|---|---|
| `name` | string | Letters, digits, `-`, `_`. Unique. |
| `preset` | `"openrouter"`, `"subconscious"`, `"fireworks"`, `"cloudflare"`, `"custom"` | Gateway. Every preset except `custom` fixes the allowed `base_url`. |
| `protocol` | `"openai-completions"`, `"openai-responses"`, `"anthropic-messages"` | Wire protocol. Must suit the preset. |
| `base_url` | string | HTTP(S) URL without credentials, query, or fragment. |
| `env_key` | string | Name of the variable that holds the API key. The key itself is never stored here. |
| `model` | string | Model ID. |

Nori also reads the older table form `[token_providers.<name>]` written for
the Pi agent and converts it on load.

## `[[agents]]`

One table per custom agent. Field meanings: [agents.md](agents.md).

| Key | Type | Required |
|---|---|---|
| `name` | string | yes |
| `slug` | string | yes |
| `distribution` | table with exactly one of `local`, `npx`, `bunx`, `pipx`, `uvx` | yes |
| `distribution.local.command` | string | with `local` |
| `distribution.local.args` | array of strings | no |
| `distribution.local.env` | table | no |
| `distribution.local.wrapper` | array of strings | no |
| `distribution.local.env_remove` | array of strings | no |
| `distribution.local.runtime_dir` | absolute path | no |
| `distribution.<npx,bunx,pipx,uvx>.package` | string | with that variant |
| `distribution.<npx,bunx,pipx,uvx>.args` | array of strings | no |
| `context_window_size` | integer | no |
| `auth_hint` | string | no |
| `transcript_base_dir` | string | no |
| `loading_message` | string | no |
| `model_override.env`, `model_override.arg` | string | no |

## `[acp_adapters.<slug>]`

Unknown keys are errors. Behaviour: [agents.md](agents.md).

| Key | Type | Default | Effect |
|---|---|---|---|
| `command` | string | unset | Command line that launches the adapter, split with shell rules. |
| `version` | string | unset | Package version, range, or dist-tag overriding the built-in adapter version for `npx` or `bunx` launches. |

## `[agent_picker]`

Changes to the agents that `/agent` and a host's agent list show. By default
they show the agents included with Nori and your `[[agents]]`. `/registry` edits
this table; see [tui.md](tui.md#choose-which-agents-agent-lists). Unknown keys
are errors.

| Key | Type | Default | Effect |
|---|---|---|---|
| `show` | array of agent IDs or aliases | empty | Agents to list besides the default ones. |
| `hide` | array of agent IDs or aliases | empty | Default agents to leave out. Wins over `show`. |

The table never decides what can run: a hidden agent still starts by its ID. A
running host reads the table again when a client connects.

## Keys Nori writes

| Key | Written by |
|---|---|
| `agent` | Agent picker |
| `default_models.<agent>` | Model picker |
| `agent_picker.show`, `agent_picker.hide` | `/registry` |
| `projects."<path>".trust_level` | Trust prompt |
| `projects."<path>".tool_output` | Trust prompt |
| `projects."<path>".approval_policy` | Trust prompt (Approve all only) |
| `auth.<agent>.prefer_api_key`, `auth.<agent>.api_billing_confirmed` | `nori auth prefer-api-key`, `nori auth prefer-login` |
| `mcp_servers` | `/mcp` |
| `browser_profile`, `acp_proxy.enabled` | `/config` |
| `tui.*`, `tui.hotkeys.*`, `tui.footer_segments.*` | `/settings` and its pickers |
| `features.enable_experimental_windows_sandbox` | Windows sandbox prompt |
| `notice.*` | Dismissed warnings |
| `cli.first_launch_complete` | First-launch onboarding |

## `$NORI_HOME/.env`

`nori` loads this file into its environment at startup. Names starting with
`CODEX_` are skipped. See [commands.md](commands.md#nori_homeenv).

## Where `main` differs

- The MCP keys marked **No effect** load without a warning.
