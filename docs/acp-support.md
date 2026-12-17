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
- `standard_acp`:
  [`cli/tests/standard_acp/`](../nori-rs/cli/tests/standard_acp) (managed launches)

## Sessions

| Method             | Spec     | Client                                  | Host | Evidence                                                                                                                                             |
| ------------------ | -------- | --------------------------------------- | ---- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `initialize`       | Stable   | Yes                                     | Yes  | `acp_connection_tests::test_spawn_and_create_session`; `acp_v1::initialize_negotiates_version_one_and_advertises_the_host_contract`                  |
| `authenticate`     | Stable   | API keys for Codex and Antigravity only | No   | `acp_connection_tests::authenticated_load_reports_both_attempts_with_their_wire_ids`; `acp_v1::an_agent_that_needs_sign_in_fails_with_auth_required` |
| `logout`           | Stable   | No                                      | No   | –                                                                                                                                                    |
| `session/new`      | Stable   | Yes                                     | Yes  | `acp_v1::a_new_session_runs_a_turn_in_its_folder`                                                                                                    |
| `session/prompt`   | Stable   | Yes                                     | Yes  | `acp_connection_tests::test_prompt_receives_text_updates`; `acp_v1::a_new_session_runs_a_turn_in_its_folder`                                         |
| `session/load`     | Stable   | Yes                                     | Yes  | `harness` `prepared_agent_lifecycle::listed_agent_loads_on_the_same_connection`; `acp_v1::a_closed_session_stays_listed_and_loads_again`             |
| `session/resume`   | Stable   | Yes                                     | Yes  | `acp_connection_tests::test_resume_session_reattaches_over_session_resume`                                                                           |
| `session/list`     | Stable   | Yes                                     | Yes  | `acp_connection_tests::test_list_sessions_maps_agent_session_info`; `acp_v1::list_rows_say_which_agent_runs_a_session_and_whether_it_is_live`        |
| `session/close`    | Stable   | Yes                                     | Yes  | `acp_connection_tests::test_close_session_round_trips`; `acp_v1::a_closed_session_stays_listed_and_loads_again`                                      |
| `session/delete`   | Stable   | No                                      | Yes  | `acp_v1::a_deleted_session_is_gone_from_the_list`                                                                                                    |
| `session/fork`     | Unstable | Yes, live and saved sessions            | Managed launches relay it | `harness` `native_compact_and_branch::branch_forks_active_session`; `harness` `cross_agent_fork::a_saved_session_forks_natively_on_the_same_agent`; `pty` `fork_to_agent::a_saved_session_forks_natively_on_its_own_agent`; `standard_acp::fork_side::disabled_side_forks_preserve_ordinary_fork` |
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

| Method               | Spec   | Nori                             | Evidence                                   |
| -------------------- | ------ | -------------------------------- | ------------------------------------------ |
| `fs/read_text_file`  | Stable | Yes                              | Not tested                                 |
| `fs/write_text_file` | Stable | Yes, inside the folder or `/tmp` | `pty` `acp_mode::test_acp_write_text_file` |
| `terminal/*`         | Stable | No                               | –                                          |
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
and Codex run with `bunx` when it is installed, otherwise `npx`. Claude
Code, Codex, and Grok Build use `@latest` and Pi uses the versions below,
unless `[acp_adapters.<id>] version` pins the adapter.

| Agent        | Started as                                                        | Fetched by Nori |
| ------------ | ----------------------------------------------------------------- | --------------- |
| Claude Code  | `@agentclientprotocol/claude-agent-acp@latest`                    | Yes             |
| Codex        | `@agentclientprotocol/codex-acp@latest`                           | Yes             |
| Grok Build   | `npx @xai-official/grok@latest agent stdio`                       | Yes             |
| Pi           | `npx @openma/pi-acp@0.1.9` with `@earendil-works/pi-coding-agent@1.7.0` | Yes             |
| Antigravity  | `agy acp --disable-telemetry`                                     | No, on `PATH`   |
| OpenCode     | `opencode acp`                                                    | No, on `PATH`   |
| Cursor Agent | `cursor-agent acp`, or `agent acp`                                | No, on `PATH`   |
| Hermes Agent | `hermes acp`                                                      | No, on `PATH`   |

CI does not start the real adapters. One ignored test,
`ask_mode::real_adapters_offer_ask`, checks the Claude Code and Codex adapters
when run by hand. Steering uses an exact list of
adapter versions in [`follow_up.rs`](../nori-rs/harness/src/follow_up.rs):
claude-agent-acp 0.102.0, 0.108.1, and 0.109.0, and codex-acp 2.7.0 and 2.8.0.
Other versions, including the current `@latest`, get the follow-up as a queued
prompt instead.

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
   notices, and elicitation are not handled.
7. **Fork on the host.** The standard host face, which `nori attach` uses,
   does not advertise or serve `session/fork`. A managed launch relays
   `session/fork` to its agent when the agent advertises it.
8. **Real-adapter coverage.** CI does not run the real adapters, and the
   steering list trails the current adapter releases.
