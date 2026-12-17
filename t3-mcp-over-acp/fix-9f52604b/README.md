# MCP over ACP: lifecycle repairs after retest `8365bb8e`

These heads are for independent review. Both PRs stay open, and Dev acceptance is a separate stage. All data is synthetic. No live service, Dev, hosted worker, credential or model API was used. Earlier proof folders are unchanged.

| PR | Head | Change |
|---|---|---|
| tilework-tech/nori-sessions #3717 | `9f52604b30d7bdf2ae91c7f59f30de53f204bf72` | The three repairs below |
| tilework-tech/nori-monorepo #321 | `75ae56f3d8c0350b47e25066060cd4e19e266802` | Teardown wording now covers queued requests |
| tilework-tech/nori-handroll #37 | `33aae849` | Unchanged |

The contract is unchanged: the T3 Code v0.1.16 (`64fe9a63`) connection dialect.

```mermaid
sequenceDiagram
  participant W as Worker (harness)
  participant B as Broker hub
  participant C as Client
  W->>B: mcp/message tools/list #1 (link L, generation g)
  W->>B: mcp/message tools/list #2 (queued behind #1)
  Note over B: rotation or worker disconnect → L.generation = g+1
  B-->>W: #1 -32000 (waiter rejected)
  B-->>W: #2 -32000 (queued at generation g, never sent)
  Note over B,C: late mcp/connect answer → disconnected unused
```

| Retest blocker | Repair | Regression test (red at `8365bb8e`) | Retest `probe.sh` |
|---|---|---|---|
| 1. A retry of one server after a partial refusal was accepted without a usable link | Links the broker drops (undo, replaced harness client, closed conversation) stop counting as installed. A retry waits for a fresh connection from the harness, or is refused. | `retrying one server after a partial refusal needs a fresh connection` (ignores and restarts) | `retry A` restart=false: refused, then `-32002`. restart=true: two connects, discovery ok |
| 2. Setup succeeded when one server exited before the others started | Setup succeeds only when every declared route is connected at the same moment. A disconnect counts the route as missing again, and success is rechecked before it is reported. | `setup is refused when one server exits before the others have started` | `A exits before B`: `-32603` |
| 3. A queued second request survived teardown and reached a replacement connection | Each link carries a generation that is bumped on teardown. Queued requests from an older generation fail with `-32000`, and queued notifications are dropped. | `requests queued on a link fail with it on …` (disconnect and rotation) | `two outstanding lists`: both `-32000`, no `tools/list` at the client |

## Results on `9f52604b`

| Check | Result |
|---|---|
| New regressions at `8365bb8e` | 4 failing (`red-before-fix.txt`) |
| Pinned MCP suites | 51 + 5 pass. Full broker suite: 42202 pass, 0 fail. |
| Retest `probe.sh` (product at this head, fixture at `8365bb8e`) | 8/8 (4/8 before) |
| `edge.sh`, `adoption-routes.sh`, null-safe lifecycle, strict, adoption, bridge | 8/8, 4/4, 14/14, 6/6, 1/1, 1/1 |
| Combined real Codex and Claude, direct and managed, early and late | 8/8. First prompts list the tool, call it once and return the answer. Late Codex is refused twice. |

## Remaining limits

- Dev acceptance is pending: unmodified T3, a released Handroll and refreshed machines.
- An adopted session never negotiates resume or load, so after a broker restart a changed declaration is refused until a fresh open.
- The 15 s confirmation bounds the connect check, not the whole setup call. Adapters that start servers lazily are refused.
- srt is disabled, not supported. The client-facing wait has no separate deadline. Ordinary tool updates still enter replay.
- If the route holder changes while a connection is opening, requests already queued on that link now fail with `-32000` instead of moving to the new holder.
- Shared-turn consent remains Cliff's decision.
