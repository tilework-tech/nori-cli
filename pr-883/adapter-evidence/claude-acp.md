# claude-agent-acp: how Claude Code subagents surface over ACP

Inspected: `@agentclientprotocol/claude-agent-acp@0.119.2` (npm pack, extracted to `pkg/package/`), Claude Code 2.1.354 locally.
Local binary is 0.119.0 (not diffed). All JSON below is DERIVED FROM SOURCE, not captured: the live trace failed with
`-32000 Authentication required` (no Claude auth on this machine; `authMethods: []`). See `trace-auth-required.jsonl`.
Paths below are relative to `pkg/package/dist/`.

## The adapter has three output forms, chosen by client capabilities at `initialize`

| Form | How a client gets it | Subagent representation |
|---|---|---|
| Legacy (v1, no opt-in) | omit `clientCapabilities.subagents` | Agent/Task stays an ordinary `tool_call`; every child update is on the ROOT session, stamped `_meta.claudeCode.parentToolUseId` |
| RFD (ACP "Subagents", v1 opt-in) | `clientCapabilities: { subagents: {} }` (v1), or protocolVersion >= 2 (baseline) | each child is its own session: `subagent_update` on the parent + child traffic under the child `sessionId` |
| AIR (JetBrains draft) | `_meta.jetbrains.air.capabilities` incl. `nativeSubagentSessions` | `subagent_spawned` / `subagent_state_update` (ignore for Nori) |

Selection: `acp-subagents.js:58-71` (`subagentForm`, `clientSupportsSubagents`). Docs: upstream `docs/subagent-sessions.md`
(GitHub) and ACP spec `refs/acp-v1-subagents.md` (downloaded from agentclientprotocol.com/protocol/v1/subagents.md).

Nori CLI today (`nori-rs`, agent-client-protocol 0.15.1 / schema 0.14.0) has no reference to `subagent_update` or
`parentToolUseId`, so it currently gets the LEGACY form. Whether schema 0.14 can even deserialize `subagent_update`
is unverified (latest schema crate is 1.26.1).

## Legacy form (what Nori gets now)

### Parent Agent/Task tool_call (start)
Renderer `tool-calls/renderer.js:134-158` (`toolCall`), title/kind from `tool-calls/reporters/agent.js:4-14`,
meta from `renderer.js:609-620` (`toolUseMeta`: non-AIR gets only `{claudeCode:{toolName}}`).
```json
{"sessionId":"ROOT","update":{
  "sessionUpdate":"tool_call","toolCallId":"toolu_PARENT_A","name":"Agent",
  "status":"pending","kind":"think","title":"List files",
  "rawInput":{"description":"List files","subagent_type":"general-purpose","prompt":"Run `ls` ...","run_in_background":false},
  "content":[{"type":"content","content":{"type":"text","text":"Run `ls` ..."}}],
  "_meta":{"claudeCode":{"toolName":"Agent"}}}}
```
- `title` = `rawInput.description` (+ ` (<effort> effort)` if set), else `"Task"`. `kind` is always `"think"`.
- Tool name is `"Agent"` on current CLIs, `"Task"` on older ones; check both (`native-subagents.js:2090-2092`).
- The first `tool_call` can carry an EMPTY/partial `rawInput` while input streams; follow-up `tool_call_update`s
  refine `rawInput`/`title` (`renderer.js:160-190`, `sdk-to-acp.js:329-343`). Do not snapshot the preview from the first event.
- A parent subagent itself nested in another child also carries `_meta.claudeCode.parentToolUseId`.

### Child inner tool_call (same ROOT session, tagged)
Stamp: `sdk-to-acp.js:11-19` (`stampParentToolUseId`), applied to every update converted from an SDK message with
`parent_tool_use_id` (`sdk-to-acp.js:171-172, 278-280, 466-468, 508-509`; stream events `530-540, 605-606`).
```json
{"sessionId":"ROOT","update":{
  "sessionUpdate":"tool_call","toolCallId":"toolu_CHILD_1","name":"Bash",
  "status":"pending","kind":"execute","title":"ls","rawInput":{"command":"ls"},
  "_meta":{"claudeCode":{"toolName":"Bash","parentToolUseId":"toolu_PARENT_A"}}}}
```
Child `agent_message_chunk` / `agent_thought_chunk` are also stamped the same way (live text streams for
non-AIR clients: `v1/acp-agent.js:2214-2222`). Replay strips child text unless `forwardSubagentText`
(`v1/acp-agent.js:6790-6796`).

### Child inner tool_call_update
```json
{"sessionId":"ROOT","update":{
  "sessionUpdate":"tool_call_update","toolCallId":"toolu_CHILD_1","status":"completed",
  "rawOutput":"...","content":[...],
  "_meta":{"claudeCode":{"toolName":"Bash","parentToolUseId":"toolu_PARENT_A"}}}}
```
Caveat: the RFD runtime notes a later update of a child tool call "can lose `parentToolUseId`, for example a
progress beat after the child finished" (`native-subagents.js:76-81`). Keep a toolCallId -> parent map from the
first tagged event rather than relying on every update being tagged.

### Parent completion / failure / cancel
`renderer.js:316-372` (`result`), status from `renderer.js:105-111`.
```json
{"sessionId":"ROOT","update":{
  "sessionUpdate":"tool_call_update","toolCallId":"toolu_PARENT_A","status":"completed",
  "rawOutput":[{"type":"text","text":"<report>\nagentId: a1b2c3 (use SendMessage ...)\n<usage>...</usage>"}],
  "content":[{"type":"content","content":{"type":"text","text":"<report, trailer stripped>"}}],
  "_meta":{"claudeCode":{"toolName":"Agent"}}}}
```
- `failed` when the tool_result `is_error`. Cancellation on v1 is ALSO `failed`, with
  `_meta.claudeCode.nonExecutionKind` (e.g. user-rejected/interrupted) when the SDK says so; only v2 clients get
  `"cancelled"` (`renderer.js:96-111`, `sdk-to-acp.js:352-356`).
- `content` is cleaned by `AgentReporter.toolResult` (`agent.js:15-35`); `rawOutput` keeps the raw text incl.
  the `agentId:` trailer (text only, not structured).
- No `in_progress` status is ever sent for Agent/Task on v1: `pending` -> `completed|failed`.

### Ordinary non-subagent tool (contrast)
Identical shape, `_meta.claudeCode.toolName` = e.g. `"Bash"`, no `parentToolUseId`, `kind` per tool (Bash `execute`).

### Background agents (legacy)
- The Agent tool_call completes almost immediately ("Async agent launched..."); `run_in_background` in `rawInput` is a
  hint only: "the child of a call without `run_in_background` can run in the background too" (`native-subagents.js:1355-1357`).
- The child's inner tool calls keep arriving with `parentToolUseId` = the launching Agent call id AFTER that call is `completed`.
- The SDK `task_started`/`task_progress`/`task_notification` frames are consumed internally (`v1/acp-agent.js:4093-4180`);
  for non-AIR, non-RFD clients nothing structured is emitted for them (`NativeSubagentRuntime` disabled, `native-subagents.js:428,631,809`;
  `AsyncTaskRuntime` is AIR-only and ignores subagent tasks anyway, `async-tasks.js:18-20, 70-74`).
- Instead the PROMPT TURN IS HELD OPEN until spawned background subagents settle (`v1/acp-agent.js:476-479, 2829-2852`
  `turnAwaitingSubagents`/`settleOrDefer`). So in legacy, the only end signal for a background child is the
  `session/prompt` response.

## RFD form (`clientCapabilities.subagents: {}`) - recommended for structured children

Announcement (`native-subagents.js:1713-1725 rfdAnnouncement`, `1734-1760 announceNativeSubagent`):
```json
{"sessionId":"ROOT","update":{
  "sessionUpdate":"subagent_update","sessionId":"a1b2c3d4e5",
  "title":"List files","description":"general-purpose",
  "capabilities":{"cancel":{}},"state":{"state":"running"}}}
```
- Child id: `update.sessionId` = Claude Code agent id (SDK `task_id`), `taskId:generation:N` for some resumes
  (`native-subagents.js:1666-1681`, `1875-1876`). Parent link: the outer `sessionId` of the announcement (can be a child -> nesting).
- Labels: `title` = agent `name` ?? `description` ?? `subagent_type`; `description` = `subagent_type` unless it is the title
  (`rfdLabels`, `native-subagents.js:2015-2026`).
- Prompt: `session_message` (both views, `messageId` = launch toolUseId) (`native-subagents.js:1800-1860`).
- Child activity: normal `tool_call`/`tool_call_update`/`agent_message_chunk` with `sessionId` = child id.
- The Agent/Task launch tool_call is HIDDEN from the parent until final (`native-subagents.js:1359-1372`);
  a foreground answer arrives as `session_message` with `messageId` `<launchId>:reply` (`launchReply`, `1943-1960`).
- Lifecycle (`rfdEndState`, `native-subagents.js:1988-2013`):
  - running: `{"state":"running"}`; blocked on permission: `{"state":"requires_action"}`
  - completed: `{"state":"idle","stopReason":"end_turn"}`
  - cancelled: `{"state":"idle","stopReason":"cancelled"}`
  - failed: `{"state":"idle","stopReason":"error","error":{"code":-32603,"message":"..."}}`
  - lost/worker restart: `{"state":"idle"}` (no reason) or `{"state":"unknown"}`
- Cancel one child: `session/cancel` with the child sessionId -> `Query.stopTask` (docs/subagent-sessions.md).
- Background children: v1 parent turn ends at its result (no hold for RFD clients, `v1/acp-agent.js:476-479`);
  child updates continue after the prompt response.

## Answers
(a) Identity: legacy = parent Agent/Task `toolCallId` (children tagged `_meta.claudeCode.parentToolUseId`); RFD = `subagent_update.sessionId`.
(b) Lifecycle: legacy = parent tool_call `pending` -> `completed|failed` (cancel = failed + nonExecutionKind); background
    children have no end event except the held turn ending. RFD = `subagent_update.state` (explicit, incl. requires_action, cancelled, error).
(c) Task preview: `rawInput.description` (also the tool_call `title`); `subagent_type`; `prompt`. Latest activity:
    title of the newest tool_call with matching `parentToolUseId` (legacy) or newest tool_call in the child session (RFD).
(d) Concurrency: each parallel Agent call has its own toolCallId (legacy) / own child session (RFD); updates interleave
    and are disambiguated by those ids. Not verified live.
