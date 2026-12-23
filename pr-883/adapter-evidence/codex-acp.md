# codex-acp: how Codex subagents reach an ACP client

Versions inspected: codex-acp v2.14.1 (installed; bundles @openai/codex 0.177.3) and v2.17.0 (latest; deps @openai/codex ^0.179.0, ACP SDK ~2.15.0).
The subagent code (`src/subagents/*`, `CollabAgentReporter`, `docs/subagent-sessions.md`) is byte-identical between the two tags.
codex-acp is TypeScript, not Rust. It embeds no codex-core. It spawns `codex app-server` (CODEX_PATH or the npm `@openai/codex` dependency) and translates app-server v2 `ThreadItem`s:
`collabAgentToolCall` (tool: spawnAgent|sendInput|resumeAgent|wait|closeAgent|sendMessage|followupTask|interruptAgent|listAgents) and `subAgentActivity` (kind: started|interacted|interrupted|completed, agentThreadId, agentPath).

Placeholders: ROOT = root session ID (= Codex root thread ID), TA/TB = child Codex thread IDs, CA/CB = `ROOT:subagent:TA` / `ROOT:subagent:TB`.

## Contract selection (src/subagents/AcpSubagents.ts:48)
- ACP v1 + `clientCapabilities.subagents: {}` -> "standard" (ACP subagent sessions).
- ACP v2 -> always "standard".
- `_meta.jetbrains.air` -> AIR legacy (`subagent_spawned` / `subagent_state_update`).
- Otherwise -> "hidden": child output is NOT forwarded (CodexSubagentSubscriptions.ts:171 dispatches child events only when protocol != hidden). Only the root's collab items appear as generic tool calls, and child permission prompts are attributed to the root session.
- Nori CLI today sends `ClientCapabilities::new().fs(...)` plus `session.cursors` only (cli/nori-rs/acp-host/src/connection/acp_connection.rs:403-412), so it gets "hidden".

## Standard contract (trace.jsonl: ACP v1 + subagents:{})

Child announced on the PARENT session (outer sessionId = parent, update.sessionId = child). Emitted from StandardSubagentEventRouter.ts:409-416 (ensureAnnounced). The spawn tool call itself is suppressed (isHiddenSpawn, :69).
```json
{"method":"session/update","params":{"sessionId":"ROOT","update":{
  "sessionUpdate":"subagent_update","sessionId":"ROOT:subagent:TA","capabilities":{},"title":"A"}}}
```
- `title` = last segment of the Codex agent path, humanized (`/root/a` -> "A"; CodexAgentPath.ts:23). It is the model-chosen `task_name`, not the prompt.
- `description` = Codex `agentRole`. It was absent in this trace (:475).
- The child session ID is deterministic: `encodeURIComponent(root) + ":subagent:" + encodeURIComponent(threadId)` (SubagentAssociations.ts:16).

Lifecycle patches (ACPSessionConnection.ts:478; turnEndState at StandardSubagentEventRouter.ts:1049):
```json
{"sessionId":"ROOT","update":{"sessionUpdate":"subagent_update","sessionId":"CA","state":{"state":"running"}}}
{"sessionId":"ROOT","update":{"sessionUpdate":"subagent_update","sessionId":"CA","capabilities":{"cancel":{}}}}
{"sessionId":"ROOT","update":{"sessionUpdate":"subagent_update","sessionId":"CA","cwd":"/tmp/acp-trace-XXXX"}}
{"sessionId":"ROOT","update":{"sessionUpdate":"subagent_update","sessionId":"CA","capabilities":{"cancel":null}}}
{"sessionId":"ROOT","update":{"sessionUpdate":"subagent_update","sessionId":"CA","state":{"state":"idle","stopReason":"end_turn"}}}
```
State mapping: Codex turn completed -> idle/end_turn; interrupted -> idle/cancelled; failed -> idle/stopReason "error" + `error{code,message}`; thread closed/archived/notLoaded -> `unknown`. There is no terminal child state. A child can be re-tasked and go running again.

Task delegation (parent -> child), sent on the parent. In the live trace it has NO `content`:
```json
{"sessionId":"ROOT","update":{"sessionUpdate":"session_message",
  "messageId":"call_XXXX:to:TA","senderSessionId":"ROOT","recipientSessionId":"CA"}}
{"sessionId":"CA","update":{"sessionUpdate":"session_message","messageId":"amsg_XXXX",
  "recipientSessionId":"CA","senderSessionId":"ROOT","senderMessageId":"call_XXXX:to:TA"}}
```
Why: Codex 0.177 records the `spawn_agent` `message` argument as ciphertext (`"message":"gAAAA..."`) in the rollout, and app-server items carry no plaintext prompt for v2 path agents. The adapter omits the body (StandardSubagentEventRouter.ts:539-546 uses `transcript?.sent.get(item.id)?.text ?? null`). A plaintext body appears only when Codex supplies `collabAgentToolCall.prompt` (sendsMessage, SubagentMessages.ts:10-24).

Child final answer delivered to the parent (plaintext):
```json
{"sessionId":"ROOT","update":{"sessionUpdate":"session_message","messageId":"amsg_YYYY",
  "recipientSessionId":"ROOT","senderSessionId":"CB",
  "content":[{"type":"text","text":"`pwd` printed `/tmp/acp-trace-XXXX`."}]}}
```

Child activity streams on the CHILD session ID. These are ordinary updates (agent_message_chunk, tool_call, tool_call_update, usage_update, config_option_update):
```json
{"sessionId":"CB","update":{"sessionUpdate":"tool_call","toolCallId":"exec-UUID","name":"exec_command",
  "kind":"execute","title":"pwd","status":"in_progress",
  "content":[{"type":"terminal","terminalId":"exec-UUID"}],
  "rawInput":{"command":"pwd","cwd":"/tmp/acp-trace-XXXX"},
  "_meta":{"terminal_info":{"cwd":"/tmp/acp-trace-XXXX","terminal_id":"exec-UUID"}}}}
```

The wait call remains a root tool call. An untargeted wait gets the special title and no `session` content (:1034):
```json
{"sessionId":"ROOT","update":{"sessionUpdate":"tool_call","toolCallId":"call_ZZZZ","kind":"other",
  "title":"Wait for agent activity","status":"in_progress",
  "rawInput":{"prompt":null,"senderThreadId":"ROOT","receiverThreadIds":[],"agentsStates":{},
              "model":null,"reasoningEffort":null,"status":"inProgress"}}}
```
A targeted wait, send, or close adds `content:[{"type":"session","sessionId":"CA"}]`.

## Hidden / fallback contract (trace-fallback.jsonl: ACP v1, no subagents cap)
All updates are on ROOT. There are no child session IDs and no child output. Spawn is rendered from `subAgentActivity` (SubagentActivityReporter.ts:8-40). The tool call completes immediately, and "Complete subagent X" is a separate, later tool call:
```json
{"sessionUpdate":"tool_call","toolCallId":"call_XXXX","kind":"other","title":"Start subagent a","status":"in_progress",
 "rawInput":{"agentThreadId":"TA","agentPath":"/root/a","activityKind":"started"}}
{"sessionUpdate":"tool_call_update","toolCallId":"call_XXXX","status":"completed"}
...
{"sessionUpdate":"tool_call","toolCallId":"subagent-completed-<eventId>","kind":"other","title":"Complete subagent a","status":"in_progress",
 "rawInput":{"agentThreadId":"TA","agentPath":"/root/a","activityKind":"completed"}}
{"sessionUpdate":"tool_call_update","toolCallId":"subagent-completed-<eventId>","status":"completed"}
{"sessionUpdate":"tool_call","toolCallId":"call_WWWW","kind":"other","title":"wait","status":"in_progress",
 "rawInput":{"prompt":null,"senderThreadId":"ROOT","receiverThreadIds":[],"agentsStates":{},"model":null,"reasoningEffort":null,"status":"inProgress"}}
```
A `collabAgentToolCall` (when Codex emits one) renders with `title` = raw tool name (e.g. "spawnAgent", "wait"), `kind:"other"`, rawInput {prompt, senderThreadId, receiverThreadIds, agentsStates, model, reasoningEffort, status}, and the prompt as text `content` (CollabAgentReporter.ts:15-51).
The `_meta.jetbrains.air.subagent` flag is added only for AIR clients (AcpToolCallRenderer.ts:95).

## Contrast: ordinary root tool call (same trace)
```json
{"sessionId":"ROOT","update":{"sessionUpdate":"tool_call","toolCallId":"exec-UUID","name":"exec_command","kind":"execute",
 "title":"echo hello","status":"in_progress","content":[{"type":"terminal","terminalId":"exec-UUID"}],
 "rawInput":{"command":"echo hello","cwd":"/tmp/acp-trace-XXXX"},"_meta":{"terminal_info":{...}}}}
{"sessionId":"ROOT","update":{"sessionUpdate":"tool_call_update","toolCallId":"exec-UUID","status":"completed",
 "_meta":{"terminal_output_delta":{"data":"hello\n",...},"terminal_exit":{"exit_code":0,"signal":null,...}}}}
```

## Upstream Codex (rust-v0.177.3)
- protocol.rs:1763-1784 defines EventMsg CollabAgentSpawnBegin/End, CollabAgentInteractionBegin/End, CollabWaitingBegin/End, CollabCloseBegin/End, CollabResumeBegin/End, and SubAgentActivity ("Path-based v2 sub-agent activity", :4927).
- features/src/lib.rs:1852-1862 sets `multi_agent` (Collab) to Deprecated, default_enabled=true, and `multi_agent_v2` to Stable, default_enabled=false. `codex features list` agrees.
- Even so, the observed run used v2-style tools (`spawn_agent{task_name,message}`, `wait_agent`), `/root/<name>` paths, and `subAgentActivity` items. The trigger for that is unverified; it may be the model, gpt-6.2-sol.
