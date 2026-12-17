# MCP over ACP: same-principal attachment handoff (retest `9f52604b`)

These heads are for independent retest. Both PRs stay open. Nothing here involved a live probe, deployment or merge. All data is synthetic, using inert scripted peers and recorded delivery counts. Earlier proof folders are unchanged.

| PR | Head | Change |
|---|---|---|
| tilework-tech/nori-sessions #3717 | `d8e2368eebf638c0fda1e87158dac0105521c4af` | Handoff repair |
| tilework-tech/nori-monorepo #321 | `c240051fc0785ac87f1162ffb8433ca875bab468` | Teardown rule now covers a takeover with the same `serverId` |
| tilework-tech/nori-handroll #37 | `33aae849` | Unchanged |

```mermaid
sequenceDiagram
  participant W as Worker
  participant H as Broker hub
  participant A as Attachment A (old)
  participant B as Attachment B (same principal)
  W->>H: tools/list #1 (opening on A, connect held)
  W->>H: tools/list or tools/call #2 (queued)
  B->>H: declares same name + serverId
  Note over H: holder changes → release links → generation bumped, A's opening waiter rejected
  H-->>W: #1 -32000, #2 -32000 (once each)
  Note over A: late connect answer → disconnected unused
  W->>H: fresh tools/list
  H->>B: mcp/connect + tools/list (once)
```

**Repair.** When a staging gives a route to another attachment, the hub now releases the route's links. Before, it did this only when the client `serverId` changed. Releasing bumps each link's generation and rejects its waiters. Revocation also ends a client side that is still opening on the leaving attachment. Requests the harness sends after the takeover open on the new attachment.

## Evidence

| Check | Result |
|---|---|
| New regressions at `9f52604b` | 4 of 8 failing: list or call, for both orderings where the new attachment declares the same ID first. The close-first and different-ID controls passed before and still pass. See `red-before-fix.txt`. |
| Repo tests | 59 + 5 pass. Full broker suite: 42218 pass, 0 fail. |
| Retest `extra.sh` and `barrier.sh` | 10/10 each, up from 6/10 |
| Retest `probe.sh` (8365bb8e) | 8/8 |
| `edge.sh`, `adoption-routes.sh`, null-safe lifecycle, strict, adoption, bridge | 8/8, 4/4, 14/14, 6/6, 1/1, 1/1 |
| Combined real Codex and Claude, direct and managed, early and late | 8/8. On the first prompt the tool is listed, called once and its result returned. |

Each handoff regression records delivery counts per attachment. Before a fresh request, the old and new attachments have received 0 and 0 tool operations. After one fresh `tools/list` they have received 0 and 1. Both queued worker requests fail with `-32000` within 250 ms, and a held `mcp/connect` answered late is disconnected without being used.

The retest scripts `extra.sh`, `barrier.sh` and `probe.sh` patch the test fixture by exact text, so they ran against this product head with the pinned `8365bb8e` fixture.

## Limitations

- **The shared-turn policy is unchanged.** This repair covers only the same principal taking over its own server. Consent for other participants is still Cliff's decision.
- **Tool calls move to the new attachment.** When another attachment of the same principal declares the same server, it receives all later tool calls, and work in flight on the old attachment fails rather than moving over.
- **Earlier limits remain.** Dev acceptance is pending. After a broker restart a changed set is refused until a fresh open. The 15 s confirmation covers only the connect check. srt is disabled. The client-facing wait has no deadline of its own.
