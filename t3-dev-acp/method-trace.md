# T3 → Handroll ACP method trace

Taken from T3's own server trace (`userdata/logs/server.trace.ndjson`, one span per ACP request), UTC 2026-12-17. T3 does not record payloads, so the table shows method, count, result and the error text only. Dev session IDs are replaced with `<dev-session>`.

| Time | Phase | ACP requests (T3 → Handroll) | Result |
|---|---|---|---|
| 05:38:55 | Provider added; T3 model probe | `initialize` ×2, `session/new` (8.0 s), `session/set_config_option` ×9 | OK. Probe **claimed a Dev machine** and exited without `session/close` (released by test cleanup). |
| 05:42:52 | New T3 thread, prompt 1 | `initialize` → `session/new` ×5 (T3 retries) | **Fail** −32602 `Client MCP servers cannot be installed on the remote workspace` (~25 ms each; nothing claimed) |
| 05:49:57 | Native sessions → List sessions (project at its own local path) | `initialize`, `session/list` (with `cwd`) | OK but **0 rows**: Dev reports each session's cwd as the remote machine's workspace |
| 05:51:08 | T3 restart (namespaced project path); startup model probe | `initialize` ×2, `session/new` (9.0 s), `session/set_config_option` ×9 | OK. **Second probe claim** (released by cleanup) |
| 05:53:13 | List sessions (project path matches remote cwd) | `initialize`, `session/list` | OK, rows shown |
| 05:53:45 | Import empty test session | `initialize`, `session/load`, `session/close` | OK. Import **closes**, which releases the Dev machine |
| 05:54:20 | Prompt the imported empty session | (`session/load` → `session/new`) ×5 | **Fail**: load `Conversation <dev-session> has no checkpoint or conversation to resume from`; fallback new → −32602 MCP rejection |
| 05:55:06 | List + import seeded test session | `initialize`, `session/list`; `initialize`, `session/load`, `session/close` | OK. History (1 seed turn) rendered from the load replay |
| 05:55:48 | Prompt 1 in imported thread | `initialize`, `session/load` (10.1 s, restores released machine), `session/prompt` (2.2 s) | **OK**, reply streamed in and turn completed |
| 05:56:17 | Follow-up (continuity) | `session/prompt` (1.6 s), same process, no new load/new | **OK**, answer used turn-1 content |
| 05:56:37 | T3 restart, reopen thread | `initialize` ×2, `session/new` (9.0 s), `session/set_config_option` ×9 (startup probe only) | Reopen showed all turns with **no `session/load`**: history came from T3's local cache. **Third probe claim** (released by cleanup) |

Totals: `initialize` 28, `session/new` 3 OK / 10 failed, `session/load` 3 OK / 5 failed, `session/list` 3, `session/close` 2, `session/prompt` 2, `session/set_config_option` 27.

## Negotiation

- T3 v0.1.16 sends `initialize` with `protocolVersion: 2` and picks v1 or v2 from the response shape (`packages/effect-acp/src/client.ts`).
- Handroll 0.86.1-next.1 (`cloud-acp`, `NORI_CLOUD_TRANSPORT=acp`) answers `protocolVersion: 1` to a v2 request, so the connection runs **ACP v1**. Checked separately with the cleanup helper, not through T3:
  `agentCapabilities = {loadSession: true, promptCapabilities: {image: true}, sessionCapabilities: {close: {}, list: {}, resume: {}}}`, `authMethods = [{id: "nori-cloud", name: "Sign in to Nori Cloud"}]`, plus a `connectionId` field.
- No `authenticate` call was needed: the isolated profile was already signed in through `nori-handroll login`.
