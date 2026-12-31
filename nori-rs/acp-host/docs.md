# nori-acp-host

Path: `nori-rs/acp-host`

## Purpose

`nori-acp-host` is the client side of ACP toward agent servers, plus the wire
side of `nori host` toward its clients. It keeps the agent registry, builds the
argv and environment for each agent, spawns the agent server, and runs one
JSON-RPC connection over its stdio with the `agent-client-protocol` SDK. It
also owns the remote transport that `nori host` serves (`/acp` and
`/sessions`, stdio, and the managed machine socket) behind the `ManagedAgent`
trait, and the durable recovery journal for managed bindings. It knows nothing
about sessions, turns, or terminals. Terms follow
[`GLOSSARY.md`](../../GLOSSARY.md).

## Modules

| Module | Main items | Role |
|---|---|---|
| `registry.rs` | `AgentKind`, `RegisteredAgent`, `AcpAgentConfig`, `build_registry`, `get_agent_config`, `resolve_agent_slug`, `list_available_agents`, `list_picker_agents`, `make_agent_ready` | Built-in agents (Claude Code, Codex, Antigravity as `gemini`, Grok Build, OpenCode, Cursor, Hermes, Pi), custom `[[agents]]`, providers |
| `adapter_launch.rs` | `COMMAND_ENV_PREFIX` | `NORI_ACP_COMMAND_<SLUG>` overrides, adapter version pins, the notice before an `npx`/`bunx` download |
| `catalog/` | `CatalogAgent`, `CatalogStore`, `Host`, `launch`, `make_ready`, `featured` | Agents described by ACP registry metadata: keep the last good registry, map its IDs to Nori's, choose the user's program, an archive, `npx` or `uvx` for this machine, and download what is missing |
| `agent_picker.rs` | `set_agent_picker`, `agent_listings`, `selection_of`, `fetch_unknown_picker_agents` | The `[agent_picker]` selection of this process, and the full list a user chooses it from |
| `agent_command.rs` | `parse_agent_command`, `agent_command_line` | Turn an `--agent-command` line into an `AgentConfigToml` with `distribution.local`; recover the quoted line from its slug |
| `launch.rs`, `launch/owned_runtime.rs` | | Literal argv for the stdio server and an optional outer launcher; lifetime of materialized runtime folders |
| `token_launch.rs`, `token_provider.rs` | | Apply the selected credential to the agent child only; write Pi's private provider profile |
| `connection/acp_connection.rs` | `AcpConnection` | Spawn, `initialize`, requests, notifications, graceful shutdown |
| `command.rs` | `spawn` | Runs one command in its own process group, streams its output, and reports its exit. Shared by ACP `terminal/*` and the user's `!` commands |
| `connection/terminals.rs` | `TerminalRegistry` | Client-side ACP `terminal/*` command execution, UTF-8-safe bounded output buffering, process-group cleanup, and `ToolCallContent::Terminal` output enrichment (opt-in service only; does not restrict or intercept harness-native command execution such as Claude Code or Codex) |
| `connection/cursors.rs` | `Cursors` | Track session-scoped ACP fork points and their revocation |
| `connection/auth_status.rs` | `AgentAuthStatus` | Draft ACP `auth/status` query: capability check, 3 s bound, RFD and Claude Agent response shapes |
| `connection/child_lifecycle.rs` | `AgentProcess`, `ChildHandle`, `StderrTail`, `SHUTDOWN_GRACE` | Exit watcher, process-group sweep, shared stderr tail |
| `connection/mod.rs` | `ConnectionEvent`, `DelegatedRequest` | Raw events in source order, requests the client must answer |
| `connection/mcp.rs` | | `McpServerConfig` to ACP `McpServer`, env expansion |
| `connection/wire_log.rs` | | ACP wire recording when the ACP proxy config is enabled |
| `remote/` | `RemoteAcpServer`, `ManagedAgent`, `ManagedClient`, `ManagedReply`, `ManagedSubscription`, `HostConnection`, `SIDE_SESSION_META` | Host transport: WebSocket (`host_wire.rs`), machine socket (`standard_wire.rs`), controller admission (`host_control.rs`), client limit (`client_limit.rs`), client (`client.rs`) |
| `recovery/` | `Recovery`, `Checkpoint`, `SharedRecovery`, `journal` | Durable control and message correlation for an opted-in managed binding |
| `agent_error.rs` | `AgentError`, `AgentErrorKind`, `failure_message`, `agent_error_message` | The only reader of agent errors: what the code means, the agent's words, and advice. Other crates must not read `error.data` or match error text themselves |
| `antigravity.rs` | `TurnErrors` | Turn a failure `agy` reports as a reply into a JSON-RPC error, from the error step it records in its database. Used by `AcpConnection` and the managed relay. See [docs/agents.md](../../docs/agents.md#errors-from-an-agent) |
| `patch.rs` | `create_patch_with_context` | Unified diff with line context for an agent's edit |

```text
          nori host clients                       session runtime (nori-harness)
     (/acp WebSocket, stdio, machine socket)            |  implements ManagedAgent
                    |                                   |  drives AcpConnection
                    v                                   v
  remote::RemoteAcpServer --ManagedAgent trait--> [ HostService / ManagedRemoteHost ]
                                                        |
  registry + adapter_launch + launch + token_launch ---> AcpConnection::spawn
                                                        |  JSON-RPC over stdio
                                                        v
                                                 agent server process
```

The trait inverts the dependency. `nori-acp-host` defines `ManagedAgent` and
serves it. The session runtime implements it. So the transport never imports
the runtime.

## Dependency direction

```text
nori-harness --> nori-acp-host --> nori-config, nori-protocol,
                                   codex-rmcp-client, codex-utils-string,
                                   agent-client-protocol (SDK)
```

`nori-acp-host` must not depend on `nori-harness`, `nori-host-runtime`,
`nori-tui`, or any terminal crate. It is the only product crate that depends
on the ACP SDK (`nori-cli` uses it only as a dev-dependency for tests).

## Invariants

- `ConnectionEvent::Acp` carries foreground ACP traffic for the runtime to
  reduce. The connection consumes draft `cursor_update` notifications before
  the pinned SDK decodes them. A turn cursor must allow forking and point
  after the final entity of that turn. Replay replaces the available cursors.
- A private checkpoint uses `session/fork` and `session/close` without
  changing the foreground configuration or emitting `SessionClosed`.
- `spawn` bounds `initialize` at 15 s (`INITIALIZE_TIMEOUT`), under the
  callers' 20 s preparation timeouts, and reports the agent's stderr tail.
  The timeout returns directly: dropping the handshake closes the agent's
  stdin, and an agent that then exits must not be reported as a crash.
- `initialize` is sent untyped and its raw result is kept
  (`AcpConnection::initialize_result`), because the pinned schema drops
  capabilities it does not model, such as `agentCapabilities.auth.status`.
- Shutdown closes the child's stdin first. The agent treats stdin EOF as its
  shutdown signal. After a grace period the host kills what is left, including
  the process group on Unix. The default is `SHUTDOWN_GRACE` (25 s). A
  stopping `nori host` gives its adapters 2 s. `nori-handroll cloud-acp` depends on
  this to release its broker session cleanly.
- Only the exit-watcher task owns the `Child`. Other code observes the exit
  through a watch channel and requests a kill through a `Notify`.
- Credentials go only to the agent child, after all reusable configuration is
  built. Never log a credential; Codex ACP logs its JSON config at startup.
- The spawned agent does not inherit `CODEX_HOME`
  (`acp_connection.rs` removes it), so the Codex agent uses its own home.
- Adapter pins and `NORI_ACP_COMMAND_*` precedence are user-facing facts owned
  by [`docs/agents.md`](../../docs/agents.md). Native-ACP harnesses (`gemini`,
  `grok-build`, `opencode`, `cursor`, `hermes`) prefer the user's installed
  binary on `PATH`; `grok-build` falls back to `npx @xai-official/grok` when
  `grok` is absent or `[acp_adapters.grok-build] version` is set. For local Pi
  launches without a version pin, the [registry](src/registry.rs) runs
  `openma-pi-acp` directly from `PATH` when a Pi SDK (`pi` on `PATH` or
  `PI_ACP_PI_PACKAGE_DIR`) is present; otherwise the
  [launcher](src/launch/openma.cjs) prefers a compatible user-installed Pi
  (`PI_ACP_PI_PACKAGE_DIR`, project `node_modules`, or `pi` on `PATH`) and
  falls back to the bundled SDK when none is installed or the local copy is
  outside OpenMA's peer range. The registry also defaults
  `PI_ACP_QUIET_STARTUP=1` and `PI_SKIP_VERSION_CHECK=1` for Pi when unset.
  Managed launches use the deployment's adapter path.
- A catalog agent has no `AgentKind`. `get_registry` places it between the
  built-in and the custom agents and drops it when either has its ID. Add an
  upstream fact to `catalog/featured.json`, not to code; code holds only what
  the registry format cannot say (program names, sign-in commands).
- `catalog/identity.rs` alone decides which agent a registry ID is. A registry
  entry for an agent with an `AgentKind` is dropped, so each agent has one
  launch path. Nori's `gemini` is Antigravity; the registry's is `gemini-cli`.
- `CatalogStore` replaces `acp-agents/registry.json` only with a usable v1
  registry. Reading the catalog never waits for the network; it stats the file,
  so a change made by another process is seen.
- `list_available_agents` is every agent this Nori knows, including ones this
  machine cannot start, and is the list to check an agent ID against.
  `list_picker_agents` is the shorter list pickers show, plus the current
  agent. Never refuse an agent because a picker does not list it.
- The picker selection is one value per process, like the agent registry. Each
  entry point sets it after `initialize_registry`; until then pickers show the
  default list. Names in it resolve when a list is built, not when it is set,
  so an alias or an agent that a later registry copy adds still matches.
- `selection_of` turns the checked rows into changes to the default list. It
  keeps saved names that have no row, so saving on a machine with an older
  registry copy does not lose them. `fetch_unknown_picker_agents` looks for
  such names under `show` when the TUI starts.
- `catalog::launch` decides and touches no network, so any caller may ask how
  an agent would start. `AcpAgentConfig::make_ready` downloads. Call it, or
  `nori_harness::runtime::make_agent_ready`, before any start timeout.
- Registry entries are untrusted input: `CatalogAgent::from_registry_entry`
  rejects an ID, version, program path or address that could leave the agent's
  folder or skip HTTPS. A version folder is renamed into place when complete,
  so its existence means it is usable. A checksum mismatch never falls back to
  an older version.
- An `--agent-command` agent's slug is its program name plus a hash of the
  program and arguments. So it does not replace a built-in or configured
  agent, and the same command finds its agent again on resume. The arguments
  themselves stay out of the slug, because transcripts record it.
  `agent_command_line` returns `None` for every other agent; callers use that
  to tell the two apart.
- The host wire (endpoints, auth, control roles, client limit, side sessions,
  error codes) is owned by the host contract
  (`nori-monorepo: docs/specs/nori-cli/host-contract.md`). Every `_nori/*`
  method and `nori.dev/*` key is registered in
  `nori-monorepo: docs/acp-extensions.md`. Change the contract first.
- A host has at most one controller. Watchers receive updates only. Mutation
  admission is serialized in `remote/host_control.rs`.
- `host_wire.rs` decides per connection whether the client is local, that is
  on the host's machine. Local means the foreground in-process pipe, or a
  WebSocket client whose `x-nori-local-token` upgrade header matches the
  host's local token (`ManagedClient::connect_local`; compared in constant
  time, like the bearer token). Every other client is remote: other
  WebSockets, the lifecycle socket, and every other stdio client, which may be
  relayed from anywhere. A wrong local token connects as remote, not `401`.
  Peer addresses cannot decide this, as the host listens only on `127.0.0.1`
  and tunnels and relays arrive from there too.
- Only local clients may run `_nori/session/shell` or its `cancel`. For a remote client
  `host_wire.rs` sets `capabilities.nori_sessions.shell` to `false` in its
  `initialize` reply and answers the method with `-32018`
  (`nori_protocol::REMOTE_SHELL_UNSUPPORTED`) after controller admission
  (watchers still get `-32016`) and before the call reaches `ManagedAgent`,
  so nothing runs and no session is looked up. `bind_host_with_limit` takes
  the local token as an option; with none, every WebSocket client is remote,
  and it rejects a local token that is empty or equal to the bearer token.
- While `host_wire.rs` writes a subscription's replay, it moves live events
  off the subscriber's bounded queue into a backlog of up to
  `REPLAY_BACKLOG_EVENTS` (4,096) and sends them after the replay, in order.
  A long replay therefore does not count against the live queue. A client
  too slow to read still fills the queue and is dropped. The managed host
  sizes that queue to its journal's retention (see `nori-rs/harness/docs.md`).
- MCP forwarding and OAuth behavior are owned by [`docs/mcp.md`](../../docs/mcp.md).

## Tests

| What | Where |
|---|---|
| Connection, spawn, shutdown, delegated requests | `src/connection/acp_connection_tests.rs` |
| Recovery journal | `src/recovery/tests.rs`, `src/recovery/journal/tests.rs` |
| Other unit tests | `#[cfg(test)]` modules in `src/` |
| Adapter launch, catalog agents, agent picker, Cursor, Pi, provider model preferences, managed host | `tests/*.rs` |

Run:

```sh
cd nori-rs && cargo test -p nori-acp-host
```

Connection tests in `acp_connection_tests.rs` spawn `mock_acp_agent` and skip
when it is missing. Build it first with `cargo build -p mock-acp-agent`. End-to-end host
transport tests live in `nori-rs/cli/tests/host_lifecycle/`.

## Where `main` differs

- c08: MCP OAuth credentials fall back to `CODEX_HOME/.credentials.json`
  through `codex-rmcp-client`, not to a file under `NORI_HOME`.
