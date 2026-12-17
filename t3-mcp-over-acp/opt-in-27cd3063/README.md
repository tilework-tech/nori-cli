# MCP forwarding opt-in: synthetic proof

Heads: Sessions #3720 `27cd3063` (on #3717 `aff3bf96`), Handroll #38 `6784e34` (on #37 `33aae849`), registry monorepo #322 `c5946af` (on #321 `47b6c90`). All data is synthetic; the tool is an inert in-process `synthetic_echo`.

![Off by default, on when the supplier opts in](opt-in.png)

## The opt-in

The person supplying the tools adds one variable to the `nori cloud` agent environment in T3 Code:

```
NORI_CLOUD_TRANSPORT=acp
NORI_CLOUD_FORWARD_MCP=1
```

`nori cloud` then sends `_meta["nori/forwardClientMcp"]: true` on `initialize`, and sends it again on every reconnect. Nothing else counts as an opt-in: T3 declaring its server, joining a chat, or choosing the ACP transport.

| | Off (default) | On |
|---|---|---|
| `initialize` | `mcpCapabilities.acp: false` | `acp: true`, key echoed |
| Declared servers (T3 acp or stdio fallback) | Ignored unread: not staged, logged or run | `acp` entries forwarded; stdio, HTTP and SSE skipped unread |
| Client tool traffic | 0 frames | One `tools/call` per harness call |
| Shared chat | n/a | Another participant's prompt can use the tool |
| Reconnect without the opt-in | n/a | 0 client frames; calls fail `-32000`; chat works |

```mermaid
flowchart LR
  T[T3 Code v0.1.16] --> H[nori cloud]
  H -->|default| B1[broker: acp false, ignore mcpServers]
  H -->|NORI_CLOUD_FORWARD_MCP=1| B2[broker: acp true, forward acp servers]
```

## Results

- `red-broker-aff3bf96.txt`: 7 new opt-in tests fail on the #3717 head.
- `red-broker-review-followup.txt`: 7 more red tests from the review follow-up (opted-in mixed lists, Native host).
- `green-broker-27cd3063.txt`: `mcp-over-acp.test.ts` passes 68 of 68. The full broker suite passes 42,270 with 0 failures; `tsc`, boundaries and biome are clean.
- `green-handroll-6784e34.txt`: the env parsing, `initialize`/reconnect opt-in, pre-sign-in capability and malformed `_meta` tests pass, along with all existing connector tests.

## Limits

- Dev acceptance needs a released Handroll with #38 (after `handroll-v0.86.1-next.1`), Sessions #3717 and #3720 on Dev, and refreshed machines.
- After a supplier reconnects without the opt-in, the harness still lists the old server until the conversation is closed; its calls fail with `-32000`.
- No live T3 run; T3's selection logic was read from v0.1.16 source (`provider-acp/src/server/AcpSessionRuntime.ts` `sessionMcpServers`).
