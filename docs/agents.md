# Agents

This reference lists the agents the Nori CLI can run, how it starts each
one, and how you change the launch command, the adapter version, and the
model. Terms follow the [glossary](../GLOSSARY.md). The mapping between CLI
agent IDs and Sessions harness IDs is in the monorepo glossary
(`nori-monorepo: GLOSSARY.md`, section "Agent IDs"). This page does not
repeat it.

An **agent** is the ACP agent server that Nori starts for a session. It is a
harness with native ACP, or a harness behind an ACP adapter. Nori talks ACP v1
to it over the child's stdin and stdout.

## Choose an agent

| Where | How | Default |
|---|---|---|
| `config.toml` | `agent = "<id>"` | `claude-code` |
| Command line | `--agent <id>` on `nori`, `nori exec`, `nori host`, and `nori host new`. `-a` is the short form on `nori` and `nori host`. | the `agent` key |
| Command line, no config entry | `--agent-command "<command>"` on `nori`, `nori -p`, `nori exec`, and `nori resume`. See [Run a local agent once](#run-a-local-agent-once). | none |
| TUI | `/agent`; [`/registry`](tui.md#choose-which-agents-agent-lists) chooses what it lists | the `agent` key |
| `nori host` client | `_meta["nori/agent"]` on `session/new` | the host's agent |

- `--agent` changes the agent for this run only. It does not change the
  `agent` key.
- IDs are case-insensitive. An alias resolves to its agent ID.
- A configured `[[agents]]` slug wins over a built-in alias with the same
  spelling.
- An unknown ID fails the session start. On `nori host`, `session/new` gets
  `-32602`.

For every flag, see [commands](commands.md). For the host wire rules, see
`nori-monorepo: docs/specs/nori-cli/host-contract.md`.

## Run a local agent once

`--agent-command` starts any ACP agent on your machine for one run, without an
`[[agents]]` entry. For example, with [Goose](https://github.com/block/goose)
installed:

```sh
nori --agent-command "goose acp"
nori exec --agent-command "goose acp --with-builtin developer" "List the open TODOs"
```

- The value is one argument: the program, then its arguments. Nori splits it
  with POSIX shell quoting, so `"my-agent --profile 'two words'"` passes two
  arguments to `my-agent`. On Windows, put a path that has backslashes in
  single quotes inside the value.
- No shell runs the command. Variables, `~`, wildcards, pipes, and leading
  `NAME=value` settings are not interpreted. The agent inherits Nori's
  environment.
- The program is looked up on `PATH`. Give an absolute path for a program that
  is not on `PATH`; the agent starts in the session folder.
- It launches like a [`local` custom agent](#custom-agents-agents), and the TUI
  shows the program name as the agent's name. The agent ID is the program name
  and a hash of the command, for example `goose-91e322ce`, so the command never
  replaces a built-in or configured agent.
- It beats the `agent` key and `-c agent=...`, and Nori does not save it as
  the `agent` key. A model you pick in `/model` is saved under the agent ID and
  applies when you run the same command again.
- An empty command or an unbalanced quote is a usage error, and so is
  `--agent-command` together with `--agent`. `nori host`, `nori attach`,
  `nori cloud`, and the other subcommands refuse the flag.
- To resume the session later, give the same command again. The resume command
  that Nori prints on exit includes it.

To keep an agent, add it under [`[[agents]]`](#custom-agents-agents).

## Built-in agents

| ID | Name | Aliases | Agent server | ACP | Adapter package |
|---|---|---|---|---|---|
| `claude-code` | Claude Code | `claude`, `claude-acp`, `claude-4.5` | `<runner> @agentclientprotocol/claude-agent-acp@latest` | Adapter | `@agentclientprotocol/claude-agent-acp` |
| `codex` | Codex | `codex-acp` | `<runner> @agentclientprotocol/codex-acp@latest` | Adapter | `@agentclientprotocol/codex-acp` |
| `gemini` | Antigravity | `gemini-acp`, `gemini-2.5-flash`, `antigravity`, `antigravity-acp`, `agy` | `agy acp --disable-telemetry` | Native | none |
| `grok-build` | Grok Build | `grok` | `grok agent stdio` on `PATH`, or `npx --yes @xai-official/grok@latest agent stdio` | Native | `@xai-official/grok` |
| `opencode` | OpenCode | `opencode-v2` | `opencode acp` | Native | none |
| `cursor` | Cursor Agent | `cursor-agent` | `cursor-agent acp`, or `agent acp` when `cursor-agent` is not on `PATH` | Native | none |
| `hermes` | Hermes Agent | `hermes-agent` | `hermes acp` | Native | none |
| `pi` | Pi | `pi-acp` | `openma-pi-acp` via `npx` with OpenMA 0.1.9 (user's compatible Pi, or bundled Pi 1.11.0 fallback) | Adapter | `@openma/pi-acp` |

- **Pinned version.** Local launches use the versions in the table unless
  `[acp_adapters.<id>] version` is set. A managed host executes the adapter
  path and arguments in its launch spec (see
  `nori-monorepo: docs/specs/nori-cli/host-contract.md`, "Launch").
- **Package runner.** `<runner>` is `bunx` or `npx --yes`:
  1. `NORI_MANAGED_BY_BUN` is set: `bunx`.
  2. `NORI_MANAGED_BY_NPM` is set: `npx`.
  3. `bunx` is on `PATH`: `bunx`.
  4. Otherwise: `npx`.
- **User-owned native-ACP harnesses.** Native-ACP harnesses (`gemini`/`agy`,
  `grok-build`, `opencode`, `cursor`, `hermes`) run the user's installed binary
  on `PATH` directly. Among them, `grok-build` also falls back to
  `npx --yes @xai-official/grok@latest agent stdio` when `grok` is not on
  `PATH` (or when `[acp_adapters.grok-build] version` is pinned); the rest must
  be on `PATH` and report their install step on start failure.
- Grok Build and Pi always use `npx` when fetching from npm. Grok needs npm's
  postinstall step, which `bunx` skips.
- With a version pin, `npx` also gets `--prefer-offline`.
- Pi requires Node.js 22.19 or later. When no `[acp_adapters.pi] version` pin
  is set and `openma-pi-acp` is on `PATH` (alongside `pi` on `PATH` or
  `PI_ACP_PI_PACKAGE_DIR`), Nori runs the installed `openma-pi-acp` directly.
  Otherwise Nori launches OpenMA via `npx` and resolves Pi in this order:
  1. `PI_ACP_PI_PACKAGE_DIR`, when explicitly set.
  2. A compatible `@earendil-works/pi-coding-agent` installation in the project's
     `node_modules` or behind `pi` on `PATH` (matching OpenMA's supported range,
     `>=1.3.0 <2`).
  3. The bundled `@earendil-works/pi-coding-agent@1.11.0` fallback supplied via
     `npx` (also used when a local installation is outside OpenMA's supported
     range, with a diagnostic note on stderr).
  Nori defaults `PI_ACP_QUIET_STARTUP=1` and `PI_SKIP_VERSION_CHECK=1` for Pi
  (when unset in the environment) to suppress startup banners and update
  notices. To override OpenMA itself, set `[acp_adapters.pi] version`. If you
  pinned the previous unscoped `pi-acp` package (for example, `0.0.35`), remove
  that version to adopt the default OpenMA release. To keep the old pair, set
  `command` under `[acp_adapters.pi]` to
  `npx --yes --package=pi-acp@0.0.36 --package=@earendil-works/pi-coding-agent@1.11.0 pi-acp`
  in place of `version`.
- When the runner has not cached the package, Nori logs
  "Downloading `<package>`…" before the start.
- Agents with no npm package must be on `PATH`. The start error names the
  install step.
- More agents need no adapter code of their own: see
  [Agents from registry metadata](#agents-from-registry-metadata).
- Debug builds also offer the test agents `mock-model` and `mock-model-alt`.
  They run the binary in `MOCK_ACP_AGENT_BIN`, or `mock_acp_agent` next to the
  `nori` binary.

### Per-agent details

| ID | Context window | Model injection at spawn | Extra models in `/model` | Own transcripts read from |
|---|---|---|---|---|
| `claude-code` | 1,000,000 | env `ANTHROPIC_MODEL` | `claude-opus-4-8`, `claude-opus-4-7`, `claude-opus-4-6`, `claude-sonnet-4-6` | `~/.claude/projects` |
| `codex` | 258,000 | `model` key in env `CODEX_CONFIG` (JSON) | `gpt-5.3-codex` | `~/.codex/sessions` |
| `gemini` | 1,000,000 | none | none | none |
| `grok-build` | unknown | none | none | none |
| `opencode` | unknown | none | none | none |
| `cursor` | unknown | `--model <id>` argument | none | none |
| `hermes` | unknown | none | none | none |
| `pi` | unknown | none | none | none |

- **Codex goals.** Nori always sets `features.goals = false` in
  `CODEX_CONFIG`. Nori owns goals for Codex through the `nori-client` MCP
  server (see [MCP](mcp.md)). Nori merges these keys into any
  `CODEX_CONFIG` already in the environment. An invalid `CODEX_CONFIG` fails
  the start.
- **`CODEX_HOME`.** Nori removes `CODEX_HOME` from the environment of every
  agent it starts, so Codex reads `~/.codex`.
- **Own transcripts** feed the token count in the TUI only.

## Agents from registry metadata

Nori starts these agents from an entry in the format of the official
[ACP registry](https://github.com/agentclientprotocol/registry/blob/main/FORMAT.md),
which says where to get the agent and which arguments it takes. Four entries
ship with Nori and are in the agent picker from the start. Every other agent in
the registry starts by its ID, for example `nori --agent qwen-code`. To put one
in the picker, check it in [`/registry`](tui.md#choose-which-agents-agent-lists).

| ID | Name | Your own program | Otherwise downloaded from |
|---|---|---|---|
| `goose` | goose | `goose acp` | `github.com/block/goose` archive |
| `kimi-code` | Kimi Code | `kimi acp` | npm `@moonshot-ai/kimi-code`, through `npx` |
| `mistral-vibe` | Mistral Vibe | `vibe-acp` | `github.com/mistralai/mistral-vibe` archive |
| `unreal-agent` | Unreal Agent (alias `unreal-agent-acp`) | `unreal-agent-acp` | `github.com/tilework-tech/unreal-agent-acp` archive |

Nori takes the first of these that this machine can use:

1. The agent's program on `PATH`, whatever its version. Some registry agents
   always run from their package, because the registry does not say what their
   program is called or the name is too common to trust.
2. The archive for this platform. A Linux machine that uses musl gets only a
   musl build.
3. The npm package, through `npx`. Kimi Code asks for Node.js 24.15 or later.
4. The PyPI package, through `uvx`.

When none fits, the start fails with what is missing, for example a build for
your platform or `npx`.

- **First start.** Choosing an agent that is not on your machine downloads it,
  after a line such as "Downloading goose 1.64.0 from
  github.com/block/goose…". `nori exec` prints that line on stderr unless a
  running host starts the agent for it. The start timeout begins after the
  download.
- **Checksums.** An archive must match the SHA-256 in its entry, or it is
  deleted and the start fails. When upstream publishes no checksum, the
  download line says so. Archive addresses must be HTTPS.
- **Later starts** use the downloaded version and need no network. Archives are
  kept [under `NORI_HOME`](storage.md); npm and PyPI packages stay in the caches
  of `npx` and `uvx`. When a newer version cannot be downloaded, Nori says so
  and starts the last one it downloaded, unless you pinned a version.
- **Versions.** Nori downloads the stable version the registry lists, and for
  Unreal Agent, which the registry does not list, its latest GitHub release.
  Before a start that depends on the registry, Nori reads it again when its copy
  is over an hour old. It waits at most four seconds, then uses the copy it has.
  A program on `PATH` starts without asking the registry.
- **Shared program names.** Kimi Code and the archived Python Kimi CLI both
  install `kimi`, and a database migration tool is also called `goose`. Nori
  looks inside the program to tell them apart and skips the wrong one.
- **Environment.** Variables in the entry are set only when your environment
  does not set them.
- `[[agents]]`, `NORI_ACP_COMMAND_<ID>`, and
  `[acp_adapters.<id>] command` work as for every other agent. A `[[agents]]`
  entry with the same slug replaces the agent. `[acp_adapters.<id>] version`
  selects a release of an npm or PyPI agent and skips the program on `PATH`; an
  archive agent has no such choice.
- Like custom agents, these agents get no saved API keys and no token
  provider. When one is not signed in, the error names the command to run.

### Registry IDs

An ID is the registry's own, with these exceptions:

| Registry ID | In Nori |
|---|---|
| `antigravity-acp`, `claude-acp`, `codex-acp`, `cursor`, `grok-build`, `opencode`, `opencode-v2`, `pi-acp` | The [built-in agent](#built-in-agents) for that harness, which Nori starts its own way. The registry ID is an alias. |
| `gemini` (Gemini CLI) | `gemini-cli`, because `gemini` is Antigravity in Nori |
| `kimi` (the archived Python Kimi CLI) | `kimi`; the current agent is `kimi-code` |

`NORI_ACP_REGISTRY_URL` reads another registry in the same format, such as a
company mirror, instead of the official one and the Unreal Agent releases.

## Steering support

Steering hands a message to the agent while its turn runs. The turn rules
are in [turns](turns.md). The host steers any agent, whatever its name or
version, when both of these hold:

1. The agent answers `initialize` with `protocolVersion: 1`.
2. It advertises `_meta.steering.supported: true`.

The Claude Code (`claude-agent-acp`) and Codex (`codex-acp`) adapters
advertise it. When a check fails, a steer request goes to the prompt queue, and the
client gets the status "unsupported, queued".

## `[acp_adapters.<id>]`

Changes how Nori starts one agent.

| Key | Type | Default | Effect |
|---|---|---|---|
| `command` | string | unset | Replaces the whole launch command. Nori splits it like a shell. It must have at least one word and balanced quotes. |
| `version` | string | unset | Overrides the built-in version of the agent's npm package. Use an npm version, range, or dist-tag: letters, digits, and `. - + ^ ~ < > = * _`. No spaces. |

- The table key is an agent ID or alias. When several keys resolve to the
  same agent, the exact ID wins, then the alphabetically first alias.
- `version` on an agent without an npm or PyPI package, or on a custom agent,
  fails the start. Set `command` instead.
- `command` disables the download notice and the version pin.
- Unknown keys in the table are errors.
- An invalid entry stops the TUI and `nori host` at startup.

## `NORI_ACP_COMMAND_<ID>`

An environment variable that replaces one agent's launch command. `<ID>` is
the canonical agent ID in upper case, with `-` replaced by `_`. Examples:
`NORI_ACP_COMMAND_CLAUDE_CODE`, `NORI_ACP_COMMAND_GROK_BUILD`.

- Nori splits the value like a shell.
- The value must be UTF-8, with at least one word and balanced quotes.
- An alias does not work as `<ID>`.

### Launch precedence

For one agent, the first match wins:

1. `NORI_ACP_COMMAND_<ID>`
2. `[acp_adapters.<id>] command`
3. `[acp_adapters.<id>] version`, applied to the built-in package
4. The built-in command and package versions from the table above

## Custom agents: `[[agents]]`

Each `[[agents]]` entry adds an agent, or replaces the built-in agent with
the same slug.

| Key | Type | Required | Effect |
|---|---|---|---|
| `name` | string | yes | Name in the agent picker |
| `slug` | string | yes | Agent ID. Use lower case: Nori lowercases the requested ID before it compares. |
| `distribution` | table | yes | How to start the agent. Set exactly one form (below). |
| `context_window_size` | integer | no | Context window in tokens, for the TUI |
| `auth_hint` | string | no | Text shown when the agent fails to authenticate |
| `transcript_base_dir` | string | no | The agent's own transcript folder, relative to the home folder |
| `loading_message` | string | no | Text shown above the prompt while the agent starts, in place of `Preparing {name}…`. Beats `[tui] loading_message`; see [configuration.md](configuration.md#tui). |
| `model_override` | table | no | How Nori forces a model at spawn: `env = "<VAR>"` sets the variable to the model ID; `arg = "<flag>"` appends the flag and the model ID. When both are set, `env` wins. |

### `distribution`

| Form | Keys | Command Nori runs |
|---|---|---|
| `local` | `command`, `args` (default `[]`), `env` (default `{}`), `wrapper`, `env_remove` (default `[]`), `runtime_dir` | `[wrapper...] command args...` |
| `npx` | `package`, `args` (default `[]`) | `npx <package> args...` |
| `bunx` | `package`, `args` | `bunx <package> args...` |
| `pipx` | `package`, `args` | `pipx run <package> args...` |
| `uvx` | `package`, `args` | `uvx <package> args...` |

`local` options:

- `wrapper` is a list: a non-empty program, then its arguments. Nori puts it
  in front of `command`.
- `env_remove` removes variables from the inherited environment. A variable
  cannot be in both `env` and `env_remove`.
- `runtime_dir` must be an absolute path to an existing folder. The agent
  receives it as `NORI_AGENT_RUNTIME_DIR`. Do not also set that variable in
  `env` or `env_remove`.

Rules:

- Two entries with the same slug are an error.
- A custom agent gets no saved API keys and no token provider.
- An invalid `[[agents]]` list stops `nori host`. The TUI logs a warning and
  runs with the built-in agents only, unless a token provider is configured;
  then it stops.

Example:

```toml
[[agents]]
name = "Kimi"
slug = "kimi"
distribution = { uvx = { package = "kimi-cli", args = ["--acp"] } }
model_override = { arg = "--model" }
```

An embedding app can hide Nori branding and set its own loading text:

```toml
[tui]
branding = false

[[agents]]
name = "Goose"
slug = "goose"
distribution = { local = { command = "goose", args = ["acp"] } }
loading_message = """
Starting Goose…
This can take a few seconds."""
```

`-c tui.loading_message=...` cannot override an agent's own
`loading_message`: `-c` does not reach into `[[agents]]`. A built-in agent, an
[agent from registry metadata](#agents-from-registry-metadata), or an
`--agent-command` agent has no `loading_message` of its own, so use
`[tui] loading_message` for those. An `[[agents]]` entry with the slug of a
built-in or registry agent replaces it and can set one.

## Request history replay at startup

A long-running ACP agent can ask the local TUI to reopen a saved conversation
on launch. Advertise `sessionCapabilities.list` and `loadSession: true` in
`agentCapabilities`. In the `session/list` response, set
`_meta["nori/resumeOnStart"]` to the boolean `true` on one row whose `cwd`
matches the requested folder and whose `sessionId` is nonblank.

Nori calls `session/load` on that connection. Replay the saved messages,
including any available thought chunks, before returning the load response.
If no row matches, several match, or the agent supports only live resume,
Nori starts fresh. See [Resume a session](tui.md#resume-a-session).

## Models

### Default model per agent

`[default_models]` maps an agent ID to a model ID:

```toml
[default_models]
claude-code = "claude-opus-4-6"
codex = "gpt-5.3-codex"
```

Nori picks the model for a session in this order:

1. The model of the token provider bound to the agent. For `pi` it is
   `<provider name>/<model>`. See [auth](auth.md).
2. The last `-c default_models.<key>=<model>` on the command line whose key
   resolves to the agent. A whole-table `-c default_models=...` cancels the
   dotted overrides before it.
3. The `[default_models]` entry under the agent's ID. Without one, the entry
   under the alphabetically first alias of the agent.
4. No model: the agent uses its own default.

### How Nori applies the model

1. **At spawn.** When the agent has a model injection channel (see
   [Per-agent details](#per-agent-details), or `model_override` for a custom
   agent), Nori puts the model into it. A failure is logged and does not
   stop the start.
2. **After the session starts.** When the agent advertises a session config
   option with category `model`, and its current value differs, Nori sends
   `session/set_config_option` with the model.
   - For a built-in agent, Nori sends it only when the option lists the
     model.
   - For a custom agent, Nori always sends it.
   - A failure is logged and does not stop the session.

### Choosing a model in the TUI

- `/model` lists the model option the agent advertises.
- For a built-in agent with an injection channel, the picker also lists the
  extra models in the table above, under "Other".
- Choosing a value of a `model` option saves it as
  `[default_models].<agent ID>`.
- When the agent rejects a model typed into the custom-model input, and the
  agent has an injection channel, Nori saves the model and starts a new
  session, so the model goes in at spawn.
- When the agent refuses any other change to the model, effort or another
  option, the terminal that asked shows `Couldn't switch <option> to <value>:
  <reason>` and the option keeps its current value. The reason is described
  under [Errors from an agent](#errors-from-an-agent). Nothing is retried.

## Errors from an agent

ACP fixes an error's `code` and `message` but not the shape of its `data`, and
agents differ in where they put the reason. Nori handles every agent the same
way, at startup, on a prompt, and on a settings change:

- **The agent's own words are always shown**: the message, plus the first text
  in `data` (the whole value, or under `details`, `detail`, `message`,
  `reason`, `error` or `data`, at any depth). A generic message such as
  "Internal error" is left out when it is all the message says. If `data` has
  another shape, it is shown as JSON, cut at 300 characters. Keys that start
  with `nori/` are for programs and do not count. With nothing to show, the
  text reads "the agent gave no reason (error <code>)".
- **Only the code says what kind of failure it was.** `-32000` means the agent
  is not signed in, and `-32002` that a session or file was not found. Nori
  Cloud's own codes cover an unreachable, busy or ended session. Any other
  code is a generic failure. One exception: Nori Cloud marks an error that came
  from the agent it runs (`nori/error` in `data`, which is never shown). When
  that agent's model provider refused its credentials, the error says so and
  points at the provider's connection, not at `nori-handroll login`.
- **The text only adds advice**, after the agent's words: a sign-in hint, a
  suggestion to use `/compact`, or a note that a server error is usually
  temporary. A `loop_count` run also uses the text to decide whether to
  retry.

With debug logging on for the TUI (`RUST_LOG=nori_tui=debug`), the error is
followed by the JSON the agent sent. For a refused settings change, `message`
in that JSON is already the reason shown.

A client of `nori host` gets the agent's own `code` and `data`, with a
`message` that gives the reason.

Antigravity reports a failed turn as a reply that ends normally, and records
the failure in its conversation database
(`~/.gemini/antigravity-cli/conversations/<session ID>.db`). Nori reads that
record when a reply arrives and when the turn ends, and turns the reply into an
error. `data["nori/modelProviderError"]` carries Google's HTTP status and its
reason code; its shape is in the monorepo's `docs/acp-extensions.md`. Three
cases are not covered:

- Antigravity records nothing when a reply is cut off partway, so that turn
  still ends normally.
- A failure in background work that Antigravity resumes after a turn has no
  prompt to fail, so it is shown as a reply.
- If Nori cannot read the database, Antigravity's reply is shown as it came.

The database is private to Antigravity. After an `agy` upgrade, run
`cargo test -p nori-acp-host --test antigravity_live -- --ignored`, which checks
the installed `agy` against a fake Google.

## Related

- [Auth](auth.md): how credentials reach an agent.
- [MCP](mcp.md): MCP servers Nori passes to an agent.
- [Configuration](configuration.md): every `config.toml` key.
- `nori-sessions: broker/server/src/core-services/agents/docs.md`: agents
  on Sessions machines.
