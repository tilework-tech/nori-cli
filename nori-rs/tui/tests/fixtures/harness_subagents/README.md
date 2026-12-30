# Harness subagent fixtures

Sanitized ACP `session/update` params (one `SessionNotification` per line) that
the harness-subagent strip tests feed through the normal ACP-to-TUI path. IDs,
paths and text are synthetic; the field shapes come from the adapters below.

| File | Adapter and version | Source of the shape |
|---|---|---|
| other `claude_*.jsonl` | `@agentclientprotocol/claude-agent-acp` 0.119.0 and 0.119.2, no `subagents` client capability | Adapter source: `dist/sdk-to-acp.js` (`stampParentToolUseId`), `dist/tool-calls/renderer.js` (status, `nonExecutionKind`), `dist/tool-calls/reporters/agent.js` (title, `rawInput`). No live trace. |
| `claude_background_handback.jsonl` | `claude-agent-acp` 0.120.1, no `subagents` client capability, Claude Code hand-back mode | Adapter source: `dist/subagent-replay.js` (`Async agent launched` prefix), `dist/v1/acp-agent.js` (`turnAwaitingSubagents`). Four background sleeps acknowledged at once, each ended by a `SubagentHandback` call; `{"mockDelayMs": N}` lines pause the `mock-acp-agent` replay. The bodies of the late, untagged PostToolUse `toolResponse` updates for `Bash` and `SubagentHandback` are illustrative; only their shape (no `parentToolUseId`) matters. No live trace; evidence on `nori/pr-proofs` under `pr-883/adapter-evidence/claude-acp.md`. |
| `codex_v2_*.jsonl` | `@agentclientprotocol/codex-acp` 2.14.1 and 2.17.0 with Codex 0.177.3, no `subagents` client capability | Recorded trace, sanitized. Adapter source: `src/tool-calls/reporters/SubagentActivityReporter.ts`. The interrupt line follows `activityTitle("interrupted")`. |
| `codex_v1_collab*.jsonl`, `codex_v1_wait_timeout.jsonl` | Same adapter, Codex `collabAgentToolCall` items (including a timed-out `wait` with children still running) | Adapter source: `src/tool-calls/reporters/CollabAgentReporter.ts`, state values from `CollabAgentStatus.ts`. No live trace. |
| `opencode_task.jsonl` | `opencode-ai` 1.19.6 (`opencode acp`) | Source: `packages/opencode/src/acp/{tool,event}.ts`, `src/tool/task.ts`. No live trace. |
| `opencode_child_session.jsonl` | `@opencode/cli` 2.6.7 (`opencode acp`) | Source: `packages/cli/src/acp/{child,translate}.ts`, `packages/core/src/tool/plugin/subagent.ts`. No live trace. |
| `agy_shell.jsonl`, `agy_cancel.jsonl` | Antigravity (`agy` 1.6.3, `agy acp`) | Live traces `t2-shell` and `t4-cancel` (sanitized; full evidence on `nori/pr-proofs` under `pr-883/adapter-evidence/`). `invoke_subagent` reports `"completed"` ~20 ms after launch with no child ID or output; only permission-gated child calls appear (`<childConversationId>:<callId>`), unlinked to launch, and nothing from children appears under `--dangerously-skip-permissions`. |
| `ambiguous_tools.jsonl` | none | Ordinary and look-alike tool calls that must not produce a strip. |
