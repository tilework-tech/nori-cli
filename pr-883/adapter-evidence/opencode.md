# OpenCode ACP: how subagents (task / subagent tool) surface

Method: static source reading only. No live trace (OpenCode not installed; no provider credentials configured for it).
Sources (untrusted, read-only):
- `src/opencode-1.19.6/` = github.com/anomalyco/opencode tag `v1.19.6` (commit f4e363c8), npm `opencode-ai@1.19.6` (published 2026-11-17).
- `src2/opencode-2.6.7/` = same repo tag `v2.6.7` (2026-12-22), npm `@opencode/cli@2.6.7`. Also ships an `opencode` bin.

IMPORTANT: `opencode-ai` (1.x) is no longer the head of development. The 2.x line, published as `@opencode/cli`,
rewrote ACP and added structured child-session forwarding. The two behave very differently. Find out which package
users install before you build on either.

---------------------------------------------------------------------------------------------------
## A. opencode-ai 1.19.6 (`packages/opencode/src/...`)

### Task tool
- Input: `{ description, prompt, subagent_type, task_id?, command?, background? }`: tool/task.ts:43-62.
  `background` exists only when `OPENCODE_EXPERIMENTAL_BACKGROUND_SUBAGENTS=true` (task.ts:98-102, 362-366).
- Creates a child session: `parentID = parent sessionID`, `title = "<description> (@<agent> subagent)"`: task.ts:156-172.
- Sets tool metadata `{ parentSessionId, sessionId: <child>, model, background? }` and title=`description`: task.ts:185-195.
- Output text: `<task id="<childSessionId>" state="running|completed|error">...<task_result>..</task_result></task>`: task.ts:64-79, 341-345.
- Failure: `Subagent failed (task_id: <id>): <msg>`, `Task cancelled`: task.ts:213-223, 339-340. Abort cancels child: task.ts:321-357.
- Depth limit `subagent_depth` (default 1): task.ts:111-117.

### ACP mapping (acp/tool.ts, acp/event.ts)
- `kind`: `task` -> `"think"` (tool.ts:65-66). There is no dedicated kind and no `_meta`.
- `title`: the model-provided state title, else the tool name (tool.ts:265-268). So the title is `"task"` until
  `ctx.metadata` runs, then it becomes `description` (session/tools.ts:68-82 sets running `{title, metadata}`).
- First `tool_call` is emitted on the **pending** part, which has `input: {}` (session/processor.ts:243; event.ts:379-394).
  So `rawInput` is `{}` on `tool_call`. Full `rawInput` arrives on later `tool_call_update status:"in_progress"` (tool.ts:140-168).
- Running updates **drop `state.metadata`**, so the child sessionId is NOT visible while the task runs (tool.ts:159-167).
- Completed: `rawOutput = { output, metadata: { parentSessionId, sessionId, model, background?, jobId? } }` (tool.ts:186-199, 230-236).
- Failed: `status:"failed"`, `rawOutput = { error, metadata }`. Metadata here is only what the error path carried, which is usually undefined (tool.ts:201-228).
- **Child session activity is NOT forwarded.** The event subscription looks up `part.sessionID` in the ACP session map and
  returns if missing (event.ts:191-195, session.ts:108). Child sessions are created by the core, not via ACP
  `session/new|load`, so they are never in the map. The same drop applies to child permission requests (permission.ts:52-53).
  Inference, not verified: a child tool that needs an "ask" permission gets no ACP prompt.
- Workaround: the client can `session/load` the child id (service.ts:212-240). That registers it and replays/streams its events
  on a separate ACP sessionId. But the id is only known at completion (rawOutput), or by listing sessions.
  `session/list` uses `roots: true`, which excludes children (service.ts:249-258).

### Answers (1.19.6)
- (a) Identity: `toolCallId` of the parent `task` call (pending -> terminal). Child sessionId only at completion in
  `rawOutput.metadata.sessionId` (also parseable from `<task id=...>` in content, but don't).
- (b) Lifecycle: tool_call(pending, rawInput {}) -> tool_call_update(in_progress, rawInput full, title "task")
  -> in_progress(title=description) -> completed | failed. Background mode completes immediately with state="running"
  and `metadata.background=true`. The real finish arrives later as a synthetic parent prompt. No structured ACP signal.
- (c) Task preview: `rawInput.description` / `rawInput.prompt` / `rawInput.subagent_type` from the first in_progress update.
  Latest-activity preview: **none** (child events are dropped).
- (d) Concurrency: multiple `task` tool calls give distinct toolCallIds. Whether they run in parallel within one step was not verified.

### Representative JSON (source-derived, sanitized)
```json
{"sessionUpdate":"tool_call","toolCallId":"toolu_01","title":"task","kind":"think","status":"pending","locations":[],"rawInput":{}}
{"sessionUpdate":"tool_call_update","toolCallId":"toolu_01","status":"in_progress","kind":"think","title":"task","locations":[],
 "rawInput":{"description":"Read a.txt","prompt":"Read a.txt and report its contents","subagent_type":"general"}}
{"sessionUpdate":"tool_call_update","toolCallId":"toolu_01","status":"in_progress","kind":"think","title":"Read a.txt","locations":[],
 "rawInput":{"description":"Read a.txt","prompt":"...","subagent_type":"general"}}
{"sessionUpdate":"tool_call_update","toolCallId":"toolu_01","status":"completed","title":"Read a.txt",
 "content":[{"type":"content","content":{"type":"text","text":"<task id=\"ses_child1\" state=\"completed\">\n<task_result>\nhello\n</task_result>\n</task>"}}],
 "rawOutput":{"output":"<task id=\"ses_child1\" ...","metadata":{"parentSessionId":"ses_root","sessionId":"ses_child1","model":{"modelID":"m","providerID":"p"}}}}
{"sessionUpdate":"tool_call_update","toolCallId":"toolu_01","status":"failed","kind":"think","title":"task","locations":[],
 "rawInput":{"description":"Read a.txt","prompt":"...","subagent_type":"general"},
 "content":[{"type":"content","content":{"type":"text","text":"Error: Task cancelled"}}],"rawOutput":{"error":"Error: Task cancelled"}}
```
Contrast, ordinary shell call:
```json
{"sessionUpdate":"tool_call","toolCallId":"toolu_02","title":"bash","kind":"execute","status":"pending","locations":[{"path":"/ws"}],"rawInput":{"cwd":"/ws"}}
{"sessionUpdate":"tool_call_update","toolCallId":"toolu_02","status":"in_progress","kind":"execute","title":"ls","locations":[{"path":"/ws"}],"rawInput":{"command":"ls","cwd":"/ws"}}
{"sessionUpdate":"tool_call_update","toolCallId":"toolu_02","status":"completed","content":[{"type":"content","content":{"type":"text","text":"a.txt\nb.txt\n"}}],"rawOutput":{"output":"a.txt\nb.txt\n","metadata":{"output":"a.txt\nb.txt\n","exit":0}}}
```
(The exact text of the error string prefix and the shell metadata keys are approximate.)

---------------------------------------------------------------------------------------------------
## B. @opencode/cli 2.6.7 (`packages/cli/src/acp/...`, tool in `packages/core/src/tool/plugin/subagent.ts`)

### Subagent tool
- Renamed to `subagent`. The ACP layer aliases v1 `task` to `subagent` (cli/src/acp/tool.ts:181-190). The kind is still `"think"` (tool.ts:34-35).
- Input `{ agent, description, prompt, model?, sessionID? }` (subagent.ts:33-47). **Always background.** The call
  completes immediately with `metadata: { sessionID: <child>, status: "running" }` (subagent.ts:20-31, 207-213).
  A progress event carries `{sessionID, status:"running"}`, but ACP running updates drop metadata (tool.ts:84-98).
- Child session `title = description`, `parentID = parent` (subagent.ts:157-161).
- ACP `tool_call` now includes `name: <toolName>` (tool.ts:73-81). Completed `rawOutput = { metadata }` (tool.ts:116-124).

### Child forwarding (structured)
Two modes, chosen by a client capability (capabilities.ts:3, 11):
1. Default (no capability): child `session/update`s go out on the **parent's** ACP sessionId with
   `_meta["opencode/child-session"] = { id, parentID, depth, title? }`. Tool call ids are rewritten to `"<childId>:<callId>"`
   and titles are prefixed with `"<childTitle>: "` (child.ts:40-66; translate.ts:454-459). This applies only to children created during the
   current prompt (translate.ts:150-152). Docs: "After the prompt ends, OpenCode stops sending child session updates."
   There are no explicit created/completed status events in this mode.
2. With `initialize.clientCapabilities._meta["opencode/child-session-updates"] = true`: ext notification
   `opencode/session/child_update` (child.ts:3) with params
   `{ rootSessionId, childSessionId, parentSessionId, depth, title?, type:"status", status:"created"|"running"|"completed"|"failed"|"interrupted", error? }`
   or `{ ..., type:"update", update:<projected SessionUpdate> }` (child.ts:13-38; translate.ts:219-238, 266-279, 461-470; turn.ts:244-249).
   This mode is not in the public docs (code only). ACP spec convention prefixes extension methods with `_`. I did not check
   whether the SDK version OpenCode bundles adds that prefix, so confirm the wire method name with a live trace.
- Child permission requests reach the client with `toolCall._meta["opencode/child-session"]` and a prefixed toolCallId (permission.ts:55-68).
- `session/list` includes children with `_meta["opencode/child-session"] = { id, parentID, title? }` (service.ts:209-224).

### Answers (2.6.7)
- (a) Identity: `_meta["opencode/child-session"].id` (child sessionId). Correlate to the parent tool call through the
  completed parent `subagent` call's `rawOutput.metadata.sessionID`. There is no direct parentToolCallId field.
- (b) Lifecycle: explicit only in capability mode (created/running/completed/failed/interrupted). Default mode: infer from
  the appearance of child-tagged updates. There is no end signal.
- (c) Task preview: parent `rawInput.description/prompt/agent`, or child `title`. Latest activity: child-tagged tool_call /
  agent_message_chunk / agent_thought_chunk updates.
- (d) Concurrency: native. Each child has its own id, children are background, and nesting gives `depth`.

### Representative JSON (source/docs-derived, sanitized)
```json
{"sessionUpdate":"tool_call","toolCallId":"call_1","name":"subagent","title":"subagent","kind":"think","status":"pending","locations":[],"rawInput":{}}
{"sessionUpdate":"tool_call_update","toolCallId":"call_1","status":"completed","locations":[],
 "content":[{"type":"content","content":{"type":"text","text":"The subagent is working in the background (sessionID: ses_child) ..."}}],
 "rawOutput":{"metadata":{"sessionID":"ses_child","status":"running"}}}
{"sessionUpdate":"tool_call","toolCallId":"ses_child:call_9","name":"read","title":"Read a.txt: read","kind":"read","status":"pending","locations":[],"rawInput":{},
 "_meta":{"opencode/child-session":{"id":"ses_child","parentID":"ses_root","depth":1,"title":"Read a.txt"}}}
```
Capability mode:
```json
{"method":"opencode/session/child_update","params":{"rootSessionId":"ses_root","childSessionId":"ses_child","parentSessionId":"ses_root","depth":1,"title":"Read a.txt","type":"status","status":"created"}}
{"method":"opencode/session/child_update","params":{"rootSessionId":"ses_root","childSessionId":"ses_child","parentSessionId":"ses_root","depth":1,"title":"Read a.txt","type":"update","update":{"sessionUpdate":"agent_message_chunk","messageId":"msg_x","content":{"type":"text","text":"hello"},"_meta":{"opencode/child-session":{"id":"ses_child","parentID":"ses_root","depth":1,"title":"Read a.txt"}}}}}
{"method":"opencode/session/child_update","params":{"rootSessionId":"ses_root","childSessionId":"ses_child","parentSessionId":"ses_root","depth":1,"title":"Read a.txt","type":"status","status":"completed"}}
```

## Confidence / gaps
- 1.19.6: high confidence (direct source reading; event-drop logic is explicit). Not live-verified.
- 2.6.7: high confidence on shapes. Medium on timing (background handoff after the prompt ends, and the exact ext method prefix on the wire).
- Docs: https://opencode.ai/docs/cli/acp/ ("Child sessions" section) describe only the 2.x default mode.
