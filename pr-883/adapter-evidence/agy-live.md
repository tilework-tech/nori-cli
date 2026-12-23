# Antigravity (`agy acp`) subagents over ACP: live traces

Binary `agy` 1.6.3 (`agentInfo.version` 1.6.3), signed in with a Gemini Teams Standard OAuth account, model `gemini-4-neon-high`.
Client: `scripts/acp_trace.py` (logs all JSON-RPC, answers `session/request_permission` with `allow_once`).
Traces in `agy-traces/` are sanitized (paths -> `/work`, account data and the tier upgrade URL removed).

| Trace | Scenario | Result |
|---|---|---|
| t1-parallel | 2 subagents read a file each (no permission needed) | No child events at all |
| t2-shell | 2 subagents run `sleep N && cat` in a shell, parent calls `manage_subagents list` | Child shell calls forwarded with prefixed IDs |
| t3-mixed | 1 subagent: list dir, view file, then shell | Only the shell call is forwarded |
| t4-cancel | 1 subagent sleeping 90s, client sends `session/cancel` at 45s | Child call marked `failed`, turn `cancelled` |
| t5-skipperms | `agy acp --dangerously-skip-permissions`, subagent runs shell | No child events at all |

## Wire facts

1. **Launch.** The model calls `invoke_subagent` (one tool call per child, even when launched together).
   `tool_call` `in_progress` -> `tool_call_update` `completed` within ~20 ms. `args`/`rawInput`: `Prompt`, often `Role`
   (display name, e.g. "File A Reader"), `TypeName` (e.g. "research"), sometimes `Model`. **No `rawOutput`, no `content`, no
   `_meta`, no child ID.** "completed" means "launched", not "finished".
2. **Child identity.** A child's forwarded tool calls have `toolCallId = "<childConversationId>:<callId>"`
   (UUID before the colon). Parent calls are plain `call_<n>`. No `_meta` on any tool call or permission request.
3. **What is forwarded.** Only child steps that prompt for permission, then that call's later updates
   (`in_progress`, `completed`/`failed` with `rawOutput`). Child file reads, directory listings, thinking and
   messages are never forwarded. With agy-side auto-approval (t5) nothing from the child reaches the client.
4. **Correlation.** Nothing ties a child ID to its `invoke_subagent` call. Ordering does not help: in t2, B's first
   forwarded step arrived before A's although A was launched first.
5. **Completion.** No signal. The parent turn stays open while children run, and the parent's own message text says
   when they finish ("Sleeper A has finished..."). `manage_subagents` (`Action: list`) also returns no `rawOutput`;
   its result (names, IDs, `running` / `waiting_for_input`) is only visible in the model's prose.
6. **Cancel.** `session/cancel` on the parent kills children; the in-flight forwarded call gets `status: failed`,
   `rawOutput.exit_code: -1`, prompt result `stopReason: cancelled`.
7. **Usage.** `usage_update` carries `_meta.antigravity.turnUsage` for the parent turn only; nothing per child.

## Consequences for the subagent listing

- agy can feed a row **only when a child makes a permission-gated call**, keyed by the ID prefix. The row has no
  type/role/task label (can't map to `invoke_subagent` args), no completion, no ticker beyond gated tool titles.
- `invoke_subagent` "completed" must not be read as a finished subagent (it would print a completion cell with no reply).
- Recommendation: treat agy `invoke_subagent` as a launch marker (row with Role/TypeName/Prompt, status "launched",
  never ✓), and attach prefixed child calls as unlabeled activity rows. Or keep ordinary rendering for agy until it
  sends structured child data. Decision needed (see plan).
