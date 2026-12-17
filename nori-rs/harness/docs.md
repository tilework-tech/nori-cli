# Session runtime (`nori-harness`)

Path: `nori-rs/harness`

The crate is named `nori-harness` and will be renamed. This page calls it the
session runtime. In [`GLOSSARY.md`](../../GLOSSARY.md), "harness" alone means
the upstream coding-agent project, not this crate.

## Purpose

The session runtime runs Nori sessions on top of `nori-acp-host`. It prepares
an agent connection, starts or resumes an ACP session on it, and controls the
session through typed methods. It owns turns, the prompt queue, follow-ups and
steering, goals, compaction, rewind, fork and carried fork, undo, hooks, user shell
commands, automatic worktrees, transcripts, message history, and delegation.
It publishes one ordered stream of `nori_protocol::SessionEvent` per session.
Its `SessionManager` keeps every live session of one process, keyed by
conversation ID. It has no terminal dependency. User-facing turn behavior is
owned by [`docs/turns.md`](../../docs/turns.md); transcript files by
[`docs/storage.md`](../../docs/storage.md).

## Main modules and types

| Module | Main items | Role |
|---|---|---|
| `runtime.rs` | `AgentPrepareSpec`, `prepare_agent`, `PreparedAgent`, `CarriedFork`, `SessionStart`, `SessionFork`, `launch_session`, `HarnessHandle` | Public embedding API: prepare, activate, control |
| `backend/` (private) | `AcpBackend`, `session_reducer`, `prepared`, `nori_client_mcp`, `goal_ext`, `queue_reclaim`, `user_shell` | The per-session engine behind `HarnessHandle` |
| `normalized/` (private) | session phase | Private reduction of ACP updates |
| `fork_transfer.rs` | `build_fork_transfer`, `TransferLimits`, `ForkTransfer` | The record a carried fork receives |
| `session_event_fanout.rs` | | One unbounded primary consumer plus bounded subscribers |
| `session_manager/` | `SessionManager`, `SessionRecord`, `StartSession`, `ManagedSession`, `SessionSource` | Registry, capacity, envelopes, replay, recovery, delegation |
| `managed_remote.rs`, `managed_remote/`, `remote_agent.rs` | `ManagedRemoteHost` | Implements `nori_acp_host::remote::ManagedAgent` over the manager, including `_nori/session/queue/*` (`managed_remote/queue.rs`), `_nori/session/goal/*` (`managed_remote/goal.rs`), `_nori/session/context` (`managed_remote/context.rs`), `_nori/session/compact` (`managed_remote/compact.rs`) and `_nori/session/shell` (`managed_remote/shell.rs`); re-exports the transport types |
| `managed_launch.rs`, `managed_launch/` | `ManagedLaunches`, `LaunchRefusal`, `session_folder` | Launch admission for a managed host |
| `managed_acp.rs`, `managed_acp/` | | Relay for one admitted binding and generation; side sessions |
| `follow_up.rs`, `follow_up_rpc.rs` | `FollowUpReceipt`, `FollowUpStatus`, `supports_guarded_steering` | Follow-up delivery and steering gate |
| `permission_mode.rs` | | The three permission modes and their `approval_policy` |
| `transcript/`, `transcript_discovery.rs` | `TranscriptRecorder`, `TranscriptLoader`, `SCHEMA_VERSION` (3) | Nori transcripts; provider transcript lookup for token counts |
| `context_timeline/` | | Context usage readings at prompt boundaries; the timeline types are the wire types in `nori-protocol` |
| `instruction_files/` | | The instruction files an agent loads from a folder, with token counts; read on the host for `_nori/session/context` and by the TUI for local sessions |
| `hooks.rs`, `undo.rs`, `auto_worktree.rs`, `message_history.rs`, `custom_prompts.rs` | | Session hooks, git ghost snapshots, worktrees, `history.jsonl`, prompt files |

```text
 frontend / host                              SessionManager
       |  StartSession                          | registry: ConversationId -> record
       v                                        | capacity (max_sessions, default 8)
 prepare_agent(AgentPrepareSpec) -> PreparedAgent
       |  + SessionStart (new | resume | fork)   |
       v                                        |
 HarnessHandle --ops--> AcpBackend --> AcpConnection (nori-acp-host) --> agent
       ^                    |
       |                    v reduce (private)
       |            SessionEventFanout --> primary stream (unbounded)
       |                    |          \-> bounded subscribers
       +----- manager pump: SessionEvent -> SessionEnvelope {conversation_id, seq}
                                              -> journal, per-session stream, subscribers
```

## Dependency direction

```text
nori-host-runtime, nori-tui, nori-cli
            |
            v
      nori-harness --> nori-acp-host --> nori-protocol
            |      \-> nori-config, nori-protocol, nori-auth-providers,
            |          codex-git, codex-rmcp-client, codex-utils-string
```

The session runtime must not depend on `nori-host-runtime`, `nori-tui`,
`ratatui`, or `crossterm`. It reaches the remote transport only through the
`ManagedAgent` trait that `nori-acp-host` defines.

## Invariants

- Take a resolved `Arc<NoriConfig>`. Do not reload config while preparing,
  refreshing, launching, or resuming.
- `PreparedAgent` is the single owner of an initialized connection before a
  session exists. Activating it consumes it.
- Publish ACP unchanged in `SessionEvent::Acp`. Keep reduction private; do not
  move it into `nori-protocol` or expose a normalized enum.
- Correlate raw ACP requests and responses only by ACP `RequestId`.
- One agent process per session. The manager mints the conversation ID before
  launch and passes it as `AcpBackendConfig.conversation_id`; the transcript
  uses it as the transcript ID.
- Envelope `seq` starts at 1 per conversation, with no gaps. A resume of the
  same conversation continues it. A fork starts a new conversation.
- A bounded subscriber that falls behind is dropped and its receiver closes.
  It never slows a session or the primary consumer.
- A host subscription (`_nori/session/subscribe` in `managed_remote.rs`) may
  fall as far behind as the journal retains (4,096 envelopes by default). A
  reconnect could not replay a larger gap anyway. Restoring a failed session
  publishes thousands of envelopes within milliseconds, so a shorter queue
  dropped clients that only paused briefly.
- Remote and local mutations go through the same typed handle methods, so
  hooks, transcripts, goals, and permission policy always apply.
- `managed_remote/shell.rs` runs every `_nori/session/shell` it receives. The
  transport (`nori-rs/acp-host/docs.md`) refuses it first for watchers and
  for clients not on the host's machine, so only a local controller's call
  arrives here.
- Goal completion is proven only by `update_goal` on the `nori-client` MCP
  server (`backend/nori_client_mcp.rs`), never by a similarly named agent tool.
- Steering is gated by an adapter capability (`_meta.steering.supported`) plus
  a minimum adapter version per adapter. Otherwise a follow-up queues.
- "Fork" means ACP `session/fork` only, on the agent that issued the session
  ID. Continuing on another agent is a carried fork. Going back to an earlier
  message is rewind.
- Changing a `_nori/*` method or `nori.dev/*` key starts in
  `nori-monorepo: docs/acp-extensions.md`. Managed launch, side sessions, and
  checkpoints follow `nori-monorepo: docs/specs/nori-cli/host-contract.md`.

## Forks

Both kinds start a new conversation with its own transcript. Its
`session_meta.forked_from` names the parent; the parent session and
transcript are not touched. Field details are in
[`docs/storage.md`](../../docs/storage.md).

- **Native fork of a saved session** (`SessionStart::Fork`,
  `backend/saved_fork.rs`). The parent transcript must exist and the agent
  must advertise `sessionCapabilities.fork` and `loadSession`. The runtime
  sends `session/fork` with no MCP servers, refuses an answer that repeats
  the source session ID, and opens the new ID with `session/load`. Any
  failure leaves only the parent. The new transcript starts with the parent's
  finished history only (`fork_transfer::finished_history`): it is cut at
  the first user entry after the last answer, so a busy turn (with any
  pending request in it, such as an approval) and any follow-up injected
  into it are left out. The agent's `session/load` replay is
  not recorded again. `ForkLineage.seed_from` carries the parent transcript
  path. Like `/fork` on a live session (a separate path,
  `backend/session_swap.rs`; see
  [`docs/turns.md`](../../docs/turns.md#fork-rewind-and-undo)), the child
  copies the parent's `session_meta.fork`, so a later carried fork passes on
  the record the parent received. A native fork sends that record with its
  first prompt only when the parent never sent a prompt, because the agent
  would not hold it otherwise.
- **Carried fork** (`PreparedAgent::with_carried_fork`). ACP session IDs and
  cursors belong to the agent that issued them, so a fork onto another agent
  is an ordinary new session there. `build_fork_transfer` turns the parent
  transcript into a labelled record; the first prompt that reaches the agent
  starts with it, once, verbatim (not as a compaction summary). A queued
  prompt that is reclaimed before sending hands the record back for the next
  prompt. The transcript is not seeded; it keeps the record in
  `session_meta.fork.carried_context`.

`ForkLineage` keeps the stored `fork` meta separate from `send_record`, the
record to send ahead of the child's first prompt (if any).

Resuming a carried fork, or a native fork of one:

- When the agent loads or resumes the session, the record is sent again with
  the next prompt only if no prompt was ever sent (no `user` record). Once a
  prompt went out, answered or not, the agent's session holds the record.
- When the agent cannot load it and Nori rebuilds the session from the
  transcript (`session/new` plus a summary), the stored record is sent again
  ahead of the summary, since the new session knows nothing of it. The new
  transcript keeps `forked_from` and `fork` from the resumed one.

The record (`fork_transfer.rs`):

- Carries finished turns only: every turn up to the last prompt the agent
  answered (a prompt response, including a stop or cancel, or agent text).
  Every turn after it is left out, such as a busy turn and any follow-up
  injected into it. An error response does not finish a turn, since it may
  belong to another request.
- Carries user and agent text under one header. Agent messages separated by
  a tool call, permission request, thought, or plan become separate `Agent:`
  lines. Continuation lines of message text are indented two spaces, so a
  message line never reads as a `[Turn N]` marker. The record ends with
  `[End of the fork record.]`, which stays neutral because on a rebuilt
  resume the summary, not the user's message, follows it. Tool calls become
  past-tense notes with their final status
  (completed, failed, or did not finish). Thinking, tool output, and
  permission options and approvals are never carried.
- Keeps the newest turns within `TransferLimits` (48,000 characters in total
  and 8,000 per item by default) and shortens marked items. When the newest
  turn alone exceeds the budget, its start is cut (marked `[...shortened]`)
  and its ending kept. The header says the session continues a conversation
  the user had in an earlier session with the source agent (so it also fits
  a same-agent carried fork), how many turns were left out, that the record
  is reconstructed and not a replay, not to repeat the listed tool calls,
  and that permissions start fresh.
- Passes on the parent's own carried record when the parent has one, only
  if none of the parent's own turns were left out, and inside the same
  budget (cut from the start when it does not fit). Its header (found by the
  header's fixed last sentence) and footer are dropped. Its turn numbers are
  kept, not renumbered, so numbering continues across generations and
  matches the header's count of earlier turns left out, ancestor omissions
  included. An intro line states the range actually kept ("Turns K to N were
  carried into that conversation from an earlier one with <agent>."), or
  says part of an earlier conversation was carried when a cut leaves no
  whole turn. The parent's own turns continue after the inherited last turn.
  `turns_carried` and `turns_omitted` count inherited turns too; inherited
  turns that are dropped or cut count as omitted.
- Fails with `TransferError::NothingToCarry` when no turn is finished and
  there is no inherited record, so a child the agent never answered still
  passes on what it received. Fails with `TransferError::LimitsTooSmall`
  when the limits cannot hold the header.

## Tests

| What | Where |
|---|---|
| Runtime, queue, follow-ups, delegation, fork and carried fork, transcripts, managed launch and remote | `tests/*.rs`, `tests/session_manager/`, `tests/delegation/`, `tests/context_timeline/` |
| Shared env helpers and fixtures | `tests/support/`, `tests/fixtures/` |
| Carried fork record | `src/fork_transfer_tests.rs`, `tests/cross_agent_fork.rs` |
| Resume through the real runtime | `src/runtime_resume_tests.rs` |
| Registry rules without a process | `src/session_manager/registry_tests.rs` |
| Unit tests | `#[cfg(test)]` modules in `src/` |

Run:

```sh
cd nori-rs
cargo build -p mock-acp-agent      # or set MOCK_ACP_AGENT_BIN
cargo test -p nori-harness
```

Many integration tests drive `mock_acp_agent` through scenario environment
variables. The PTY suite (`nori-rs/tui-pty-e2e`) covers the same paths
through the real `nori` binary.

## Where `main` differs

- c01: the crate is still named `nori-harness`.
- c05: `supports_guarded_steering` (`src/follow_up.rs`) allows exact adapter
  versions (`claude-agent-acp` 0.102.0, 0.108.1, 0.109.0; `codex-acp` 2.7.0,
  2.8.0), not a minimum version per adapter.
