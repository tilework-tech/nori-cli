# Antigravity (`agy acp --disable-telemetry`): how subagents surface over ACP

Binary: ~/.local/bin/agy, `agy --version` = 1.5.13. The ACP `initialize` response reports
`agentInfo: {name:"Antigravity ACP Server", version:"1.6.3"}`. The binary is a stripped Go ELF (~270 MB, Go 1.26/1.28 markers,
google3 `third_party/jetski/...` paths). It is closed source. No public source or ACP subagent docs exist.

## Live trace: attempted, failed (no usable model credits)
- Client: ~/org/workspace/.local/research/scripts/acp_trace.py (stdlib Python. Logs all JSON-RPC to JSONL and auto-approves permissions).
- Trace: ~/org/workspace/.local/research/agy/trace.jsonl (9 lines), prompt: prompt1.txt, cwd: ws/.
- initialize, session/new and session/prompt all worked. The turn failed immediately with an `agent_message_chunk`:
  `agent executor error: ... Error 402 ... Your prepayment credits are depleted ... Status: RESOURCE_EXHAUSTED`.
- Auth came from the `GEMINI_API_KEY` env var (log: "Auth succeeded"). There is no saved OAuth token (no ~/.config/antigravity,
  no keyring) and no ADC. Other methods (`oauth-personal`, `agent-platform`) need an interactive browser login or GCP ADC.
  I did not attempt them because that would change login state.
- To unblock: top up the AI Studio project behind GEMINI_API_KEY, or have a human run `agy acp --login`, then rerun:
  `python3 -I scripts/acp_trace.py agy/trace.jsonl agy/ws agy/prompt1.txt 500 -- agy acp --disable-telemetry`

### Observed (real) wire facts
```json
{"protocolVersion":1,"agentCapabilities":{"loadSession":true,"promptCapabilities":{"image":true,"audio":true,"embeddedContext":true},
 "sessionCapabilities":{"resume":{},"close":{},"load":{},"list":{},"additionalDirectories":{},"fork":{}},"mcpCapabilities":{"http":true},
 "auth":{"logout":{}},"_meta":{"antigravity":{"tier":true,"systemPrompt":{"append":true},"autoReview":true,"turnUsage":true}}},
 "agentInfo":{"name":"Antigravity ACP Server","version":"1.6.3"},
 "authMethods":[{"id":"oauth-personal"},{"id":"gemini-api-key"},{"id":"agent-platform"}]}
```
- `available_commands_update` includes `/browser` ("Invoke a browser agent for web tasks."), `/goal`, `/schedule`, `/plan`, `/compact`.
- No subagent-specific capability is advertised in `initialize._meta.antigravity`.

## Static evidence (strings in the binary; shows intent, NOT wire shape)
Model-facing tool names: `invoke_subagent`, `manage_subagents` (actions incl. list/kill/send), `define_subagent`,
`browser_subagent` / `invoke_browser_subagent`, `send_message`, `manage_task` (background tasks).
`invoke_subagent` takes an array ("Subagents array is required and must not be empty"; "Created the following %d subagents:").
Config strings: `max_concurrent_subagents`, `subagent_type`, `subagent_id`, `parent_conversation_id`, `children_conversation_ids`.
ACP server package `third_party/jetski/cli/acp/server` symbols:
- `(*Server).watchKnownSubagents`, `sendChildStepUpdatesForGen`, `handleChildStreamLost`, `childStepPromptsClient`
- `stepTarget.isChild`, `stepTarget.conversationID`, `stepTarget.wireToolCallID`, `serverTurns.CancelSubagent`
- `messages.ToolCallMeta`, `messages.AntigravityToolCallMeta` (a `_meta.antigravity` block on tool calls exists),
  `messages.ToolCallSessionUpdate`, `ToolCallUpdateSessionUpdate`, `SessionInfoUpdateSessionUpdate`
Inference (medium): the ACP server watches subagent conversations and forwards child steps into the parent ACP session as
tool calls, with a rewritten ("wire") toolCallId. Child permission prompts likely reach the client. I could not recover the
field names inside `AntigravityToolCallMeta` (Go type metadata; redress v1.2.109 could not parse this binary: "no pclntab located").

Docs: https://antigravity.google/docs/cli/subagents (states Running / Idle / Killed, concurrent, max nesting depth 10,
"unique agent conversation IDs"). https://antigravity.google/docs/cli/acp and /docs/ide/extensions/acp say nothing about subagents or `_meta`.

## Answers
- (a) Identity: **unknown on the wire.** Internally each child is a conversation ID. Whether it is exposed (e.g. in
  `_meta.antigravity` or in the wireToolCallID) is unverified.
- (b) Lifecycle: internal states Running / Idle / Killed (docs). ACP representation unverified.
- (c) Task/latest-activity preview: probably derivable from forwarded child step tool calls. Unverified.
- (d) Concurrency: supported internally (array invoke, max_concurrent_subagents). ACP representation unverified.
**There is no reliable structured data today. Do not build an agy adapter until a live trace exists.**

## Representative JSON
Only the failure-path events above are real. There is no subagent or ordinary tool_call sample, because the model never ran.
