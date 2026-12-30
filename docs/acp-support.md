# ACP support

How much of the [Agent Client Protocol](https://agentclientprotocol.com) the
Nori CLI supports. Each row separates what the spec says from what Nori does,
and names the test that proves it.

**As of 2026-11-29.** Spec: ACP v1, schema
[`schema-v1.35.0`](https://github.com/agentclientprotocol/agent-client-protocol/releases/tag/schema-v1.35.0)
(commit
[`065b579`](https://github.com/agentclientprotocol/agent-client-protocol/tree/065b57951b6b2a91ac5eddd249e145d1f6d54545/schema/v1)).
v2 is in beta (`schema-v2.0.0-beta.4`); Nori does not speak it. Nori: `main`
at `504eb0247`, built on the Rust crates `agent-client-protocol` 0.15.1 and
`agent-client-protocol-schema` 0.14.0 with the `unstable` feature. The current
releases of those crates are 5.6.1 and 1.22.0.

Nori plays two ACP roles:

- **Client.** The terminal app, `nori exec`, and `nori host` start each agent
  as an ACP subprocess and talk to it as a client
  ([`acp-host`](../nori-rs/acp-host/docs.md)).
- **Host.** `nori host` serves its sessions as an ACP agent to other clients,
  such as `nori attach` ([`host-runtime`](../nori-rs/host-runtime/docs.md)).
  It answers `protocolVersion: 1` only.

Most tests run against [`mock-acp-agent`](../nori-rs/mock-acp-agent), not the
real adapters. "Relayed" means the host passes the update from the agent to
its clients unchanged. Test files:

- `acp_connection_tests`:
  [`acp-host/src/connection/acp_connection_tests.rs`](../nori-rs/acp-host/src/connection/acp_connection_tests.rs)
- `acp_v1`:
  [`cli/tests/host_lifecycle/acp_v1.rs`](../nori-rs/cli/tests/host_lifecycle/acp_v1.rs)
- `modes`:
  [`cli/tests/host_lifecycle/modes.rs`](../nori-rs/cli/tests/host_lifecycle/modes.rs)
- `harness`: [`harness/tests/`](../nori-rs/harness/tests)
- `pty`: [`tui-pty-e2e/tests/`](../nori-rs/tui-pty-e2e/tests)

## Sessions

| Method             | Spec     | Client                                  | Host | Evidence                                                                                                                                             |
| ------------------ | -------- | --------------------------------------- | ---- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `initialize`       | Stable   | Yes                                     | Yes  | `acp_connection_tests::test_spawn_and_create_session`; `acp_v1::initialize_negotiates_version_one_and_advertises_the_host_contract`                  |
| `authenticate`     | Stable   | API keys for Codex and Antigravity only | No   | `acp_connection_tests::authenticated_load_reports_both_attempts_with_their_wire_ids`; `acp_v1::an_agent_that_needs_sign_in_fails_with_auth_required` |
| `logout`           | Stable   | No                                      | No   | –                                                                                                                                                    |
| `auth/status`      | Draft    | Yes, at session start                   | No   | `harness` `startup_auth_notice::signed_out_agent_gets_a_sign_in_notice_at_startup`                                                                   |
| `session/new`      | Stable   | Yes                                     | Yes  | `acp_v1::a_new_session_runs_a_turn_in_its_folder`                                                                                                    |
| `session/prompt`   | Stable   | Yes                                     | Yes  | `acp_connection_tests::test_prompt_receives_text_updates`; `acp_v1::a_new_session_runs_a_turn_in_its_folder`                                         |
| `session/load`     | Stable   | Yes                                     | Yes  | `harness` `prepared_agent_lifecycle::listed_agent_loads_on_the_same_connection`; `acp_v1::a_closed_session_stays_listed_and_loads_again`             |
| `session/resume`   | Stable   | Yes                                     | Yes  | `acp_connection_tests::test_resume_session_reattaches_over_session_resume`                                                                           |
| `session/list`     | Stable   | Yes                                     | Yes  | `acp_connection_tests::test_list_sessions_maps_agent_session_info`; `acp_v1::list_rows_say_which_agent_runs_a_session_and_whether_it_is_live`        |
| `session/close`    | Stable   | Yes                                     | Yes  | `acp_connection_tests::test_close_session_round_trips`; `acp_v1::a_closed_session_stays_listed_and_loads_again`                                      |
| `session/delete`   | Stable   | No                                      | Yes  | `acp_v1::a_deleted_session_is_gone_from_the_list`                                                                                                    |
| `session/fork`     | Unstable | Yes                                     | No   | `harness` `native_compact_and_branch::branch_forks_active_session`                                                                                   |
| `session/cancel`   | Stable   | Yes                                     | Yes  | `acp_connection_tests::test_cancel_during_prompt`; `acp_v1::a_second_prompt_during_a_turn_is_busy_and_cancel_ends_the_turn`                          |
| `$/cancel_request` | Stable   | No                                      | No   | –                                                                                                                                                    |

## Prompt content and updates

| Feature                                                       | Spec   | Client          | Host           | Evidence                                                                                   |
| ------------------------------------------------------------- | ------ | --------------- | -------------- | ------------------------------------------------------------------------------------------ |
| Prompt: text, image, `resource_link`                          | Stable | Yes             | Relayed        | `harness` `session_event_boundary::ordered_prompt_content_reaches_the_acp_agent_unchanged` |
| Prompt: audio, embedded `resource`                            | Stable | Shown, not sent | Not advertised | –                                                                                          |
| Message, thought, and user chunks                             | Stable | Yes             | Relayed        | `acp_connection_tests::test_prompt_receives_text_updates`                                  |
| `tool_call`, `tool_call_update`                               | Stable | Yes             | Relayed        | `acp_connection_tests::test_tool_call_prompt_delivers_final_text_update`                   |
| `plan`                                                        | Stable | Yes             | Relayed        | `pty` `transcript_keys::ctrl_o_toggles_transcript_after_agent_sends_a_plan`                |
| `available_commands_update`                                   | Stable | Yes             | Relayed        | `harness` `native_compact_and_branch`                                                      |
| `current_mode_update`, `config_option_update`                 | Stable | Yes             | Relayed        | `acp_connection_tests::test_set_session_config_option_replaces_connection_state`           |
| `session_info_update`, `usage_update`                         | Stable | Yes             | Relayed        | `harness` `context_timeline`                                                               |
| `plan_update`, `subagent_update`, compaction updates, notices | Stable | No              | No             | –                                                                                          |

## Permissions, modes, and config

| Method                       | Spec    | Client                                | Host                                | Evidence                                                                                                                          |
| ---------------------------- | ------- | ------------------------------------- | ----------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| `session/request_permission` | Stable  | Yes                                   | Yes, to the controlling terminal    | `acp_v1::permission_requests_go_to_the_controller_only`; `acp_v1::a_pending_permission_request_is_asked_again_after_reconnecting` |
| `session/set_config_option`  | Stable  | Yes                                   | Yes, string values only             | `modes::changing_the_model_reaches_every_attached_client`                                                                         |
| `session/set_mode`           | Stable  | No; uses the adapter's config options | Yes (`ask`, `agent`, `approve-all`) | `modes::approve_all_answers_permission_requests_until_the_mode_changes_back`                                                      |
| `session/set_model`          | Removed | No                                    | No                                  | Models are config options                                                                                                         |

## Client methods and MCP

These are requests from the agent to Nori as its client.

> **Scope note:** `fs/*` and `terminal/*` are **opt-in client execution services**, not a sandbox or interception boundary. Whether an agent routes file or shell operations through them depends on how the ACP agent server is implemented. Agents whose harness executes commands directly (such as Claude Code via `claude-agent-acp` and Codex via `codex-acp`) ignore `clientCapabilities.terminal` and run commands inside their own harness/sandbox; only agents that delegate execution to the client call `terminal/*`. Among the built-in agents, Grok Build does: it runs its shell commands through Nori when Nori advertises `terminal`.
>
> A `terminal/create` with `args` runs `command` directly. One without `args` runs `command` as a `/bin/sh -c` command line (`cmd /C` on Windows), because Grok Build sends the whole line in `command`; if `command` names an existing file, it runs directly.

| Method               | Spec   | Nori                             | Evidence                                   |
| -------------------- | ------ | -------------------------------- | ------------------------------------------ |
| `fs/read_text_file`  | Stable | Yes                              | Not tested                                 |
| `fs/write_text_file` | Stable | Yes, inside the folder or `/tmp` | `pty` `acp_mode::test_acp_write_text_file` |
| `terminal/*`         | Stable | Yes (`create`, `output`, `wait_for_exit`, `kill`, `release`, plus embedded `ToolCallContent::Terminal` output) | `acp_connection_tests::terminal_*`; `pty` `acp_terminal_operations` |
| `elicitation/*`      | Stable | No                               | –                                          |

MCP servers in `session/new`: as a client, Nori passes stdio servers, and HTTP
servers when the agent advertises HTTP support. As a host, it accepts its
clients' servers and passes them to the agent
(`acp_v1::the_clients_mcp_servers_reach_the_agent_it_switches_to`), but
advertises no HTTP or SSE support. SSE servers are not supported in either
role.

Nori's own `_nori/*` methods and `nori/*` `_meta` keys are extensions, not part
of the spec.

## Adapters

How Nori starts each built-in agent ([docs/agents.md](agents.md)). Claude Code
and Codex run with `bunx` when it is installed, otherwise `npx`. The four
fetched agents use `@latest` unless `[acp_adapters.<id>] version` pins one.

| Agent        | Started as                                                        | Fetched by Nori |
| ------------ | ----------------------------------------------------------------- | --------------- |
| Claude Code  | `@agentclientprotocol/claude-agent-acp@latest`                    | Yes             |
| Codex        | `@agentclientprotocol/codex-acp@latest`                           | Yes             |
| Grok Build   | `grok agent stdio` on `PATH`, or `npx @xai-official/grok@latest agent stdio` | Fallback        |
| Pi           | `openma-pi-acp` on `PATH`, or `npx @openma/pi-acp@0.1.9` with local Pi or `@earendil-works/pi-coding-agent@1.11.0` | Fallback        |
| Antigravity  | `agy acp --disable-telemetry`                                     | No, on `PATH`   |
| OpenCode     | `opencode acp`                                                    | No, on `PATH`   |
| Cursor Agent | `cursor-agent acp`, or `agent acp`                                | No, on `PATH`   |
| Hermes Agent | `hermes acp`                                                      | No, on `PATH`   |

CI does not start the real adapters. One ignored test,
`ask_mode::real_adapters_offer_ask`, checks the Claude Code and Codex adapters
when run by hand. Steering is gated in [`follow_up.rs`](../nori-rs/harness/src/follow_up.rs):
any agent whose ACP v1 `initialize` advertises `_meta.steering.supported: true`
steers, whatever its name or version. Other agents get the follow-up as a
queued prompt instead.

## Harness subagents

Nori does not handle `subagent_update` and does not advertise the
`clientCapabilities.subagents` capability, so adapters report their own
subagents as ordinary tool calls. The terminal app reads those tool calls'
structured fields (never titles or text) to show the
[harness subagent strip](tui.md#harness-subagents). Detection is in
[`harness_subagents/detect.rs`](../nori-rs/tui/src/harness_subagents/detect.rs);
the sanitized fixtures and their sources are listed in
[`tui/tests/fixtures/harness_subagents/`](../nori-rs/tui/tests/fixtures/harness_subagents/README.md).
This adds nothing to the wire and no extension; the host relays these tool
calls like any other.

| Agent and version | Shape read | Shown | Missing | Evidence |
| --- | --- | --- | --- | --- |
| Claude Code, `claude-agent-acp` 0.119.0 to 0.120.1 | `_meta.claudeCode.toolName` `Agent` or `Task` (launch); `_meta.claudeCode.parentToolUseId` (child tool calls, message chunks, thought chunks); background launch acknowledged by `_meta.claudeCode.toolResponse.status: "async_launched"`/`isAsync` (PostToolUse hook) or result text starting `Async agent launched`; child `SubagentHandback` call (`rawInput.message`) | Per-child row, live ticker (tool title, message chunk, or `thinking…`), `m:ss` elapsed time, completion cell with final reply, failed vs cancelled (`nonExecutionKind`); background rows survive parent turn end until a hand-back, or end with the launching turn as "no report when the turn ended" (a later hand-back still prints its report) | Per-child context %/tokens and per-child end states require `clientCapabilities.subagents`; without a hand-back, a background child's outcome and duration are unknown; a background launch with neither acknowledgement marker shows as done | Adapter source (0.120.1: `dist/subagent-replay.js`, `dist/v1/acp-agent.js` `turnAwaitingSubagents`); live staggered trace (0.120.1, Claude Code 2.1.355, `claude_live_staggered.jsonl`), turn held open until the last child reported |
| Codex, `codex-acp` 2.14.1 and 2.17.0 with Codex 0.177.3 | `rawInput.{agentThreadId, agentPath, activityKind}`; collaboration calls `rawInput.{senderThreadId, receiverThreadIds, agentsStates}` | Per-child row, start/completion/interrupt per thread, collaboration states/prompts/messages, completion cells; timed-out `wait` keeps running rows | No live ticker or task text for v2 subagent activity (Codex encrypts spawn messages and omits child calls without `subagents` capability) | Recorded trace for activity; live staggered trace (2.18.0, Codex 0.180.0, `codex_live_staggered.jsonl`); adapter source for collaboration |
| OpenCode, `opencode-ai` 1.19.6 | `kind: think` with `rawInput.subagent_type` | Per-child row with description, completion cell unwrapping `<task_result>` or error; explicit `background` survives turn end | No live ticker (the adapter drops child events) | Source only |
| OpenCode, `@opencode/cli` 2.6.x | `kind: think` with `rawOutput.metadata.{sessionID, status}`; `_meta["opencode/child-session"]` (child tool calls, message/thought chunks) | Per-child row, live ticker (tool titles, chunks, `thinking…`), persists across parent turn end as background | No explicit end event in default mode | Source only |
| Antigravity, `agy` 1.6.3 and 1.6.6 | `kind: other` with `rawInput.{TypeName, Prompt}` (and optional `Role`) on `invoke_subagent` | Per-child row with `TypeName` and `Role`/`Prompt`, shown as launched, with no elapsed time, until turn end (never `✓`); a failed launch prints a `✕` cell; permission-gated child calls (`<childId>:<callId>`) stay plain transcript cells | `invoke_subagent` reports `"completed"` ~20 ms after launch with no child ID or output; no completion signal, no child reads/messages/thinking, and no child calls under `--dangerously-skip-permissions`; advertising `clientCapabilities.subagents` changes nothing (1.6.6) | 5 live traces (`agy` 1.6.3), sanitized fixtures `agy_shell.jsonl` and `agy_cancel.jsonl`; live check on 1.6.6 |

Tests: `chatwidget/tests/harness_subagents.rs` in
[`nori-tui`](../nori-rs/tui/src/chatwidget/tests/harness_subagents.rs)
replays each fixture; `pty` `harness_subagents` replays the Claude fixture
through `mock-acp-agent` (`MOCK_AGENT_REPLAY_UPDATES`).

## Gaps

Open work, most important first. Mismatches between Nori's own specs and its
code are in [spec-gaps.md](spec-gaps.md).

1. **Old SDK crates.** Nori uses 0.15.1 and 0.14.0. Several gaps below need
   the current crates.
2. **Request cancellation** (`$/cancel_request`) in both roles.
3. **Boolean config options.** The terminal app shows them but does not
   advertise `session.configOptions.boolean`, and the host accepts string
   values only.
4. **Prompt capabilities.** The client does not check the agent's
   `promptCapabilities` before sending an image, and the host advertises
   `image: false` while relaying images.
5. **Sign-in.** No `logout`, no terminal sign-in, and the host offers no
   `authMethods`.
6. **Newer stable updates.** Plan operations, subagents, compaction updates,
   notices, and elicitation are not handled. Advertising
   `clientCapabilities.subagents` would give explicit subagent lifecycle
   updates instead of the tool-call shapes above (not from Antigravity), but
   it changes adapter behavior and needs the newer schema crate and host
   routing.
7. **Fork on the host.** The host does not advertise or serve `session/fork`.
8. **Real-adapter coverage.** CI does not run the real adapters, and the
   steering list trails the current adapter releases.
