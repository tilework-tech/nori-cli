# MCP over ACP: lifecycle fixes after retest `3da22136`

These are candidate heads for independent retest. Both PRs stay open, and live Dev acceptance is still pending. All data is synthetic. No live service, Dev, hosted worker, credential or model API was used.

| PR | Head | Change |
|---|---|---|
| tilework-tech/nori-sessions #3717 | `8365bb8ea3b96c91a26b35bca124b11821e3270a` | Fixes for the five lifecycle findings |
| tilework-tech/nori-monorepo #321 | `3e91d32277308f90138479b5d91a5edbc8581cef` | Request-ID and teardown wording |
| tilework-tech/nori-handroll #37 | `33aae849` | Unchanged |

The contract is unchanged: T3 Code v0.1.16 (`64fe9a63`), connection dialect, ACP schema before `ef4613d`.

```mermaid
flowchart LR
  D[Declaration] -->|all servers connect| I[Installed: live links per route]
  D -->|any server missing| U[Undo whole declaration: drop its routes' links, fail their calls -32000]
  I -->|harness disconnects last link| R[Not installed: re-verify on next declaration]
  I -->|rotation / leave / close| T[Link teardown: both directions fail -32000 once, late answers dropped, late opens disconnected]
```

## Findings and fixes

| Retest finding | Fix | Regression test (red on `3da22136`) | Retest harness on this head |
|---|---|---|---|
| 1. A partial installation was refused, but the refused client still got discovery | The undo drops the links the harness opened on routes this declaration created, which fails their calls and disconnects their client sides. It also releases routes the declaration took over. | `a declaration refused because one server did not start…` | `edge.sh`: partial installation stops discovery (discovery `-32002`, client traffic empty) |
| 2. A rotation during connect kept the retired ID | `release` also ends links whose client side is still opening. The broker checks that the holder and `serverId` are still current after each step of an open. A connection that answers late is disconnected and never used. | `a server ID rotated while its first connection opens…` | `edge.sh`: rotation during connect (early `-32000`; `retired` only disconnected) |
| 3. An expired installation still counted | Verification uses live links per route on each harness client. A worker `mcp/disconnect` of the last link retires the route, including one the bridge reported. | `a server whose last connection the harness closed…` | `edge.sh`: re-declare after the only shim exits is refused |
| 4. Pending reverse requests accepted late replies | Client-to-harness requests are tracked per link and fail once with `-32000` on teardown. Late answers are dropped. | `a client request to the harness's side ends at once on…` (disconnect and rotation) | `edge.sh`: held reverse `roots/list` on disconnect and on rotation |
| 5. Adoption depended on report order | The opened set and the reported set are compared as sets. | `an adopted harness reporting the declared servers in another order…` | `adoption-routes.sh`: changed, one, same and reversed all pass |

## Results on `8365bb8e`

| Check | Result |
|---|---|
| New regressions on `3da22136` | 6 failing (`red-before-fix.txt`) |
| Repo tests | 46 + 5 pass; full broker suite 42192 pass, 0 fail |
| Retest `edge.sh` | 8/8 (5/8 at `3da22136`) |
| Retest `adoption-routes.sh` | 4/4 (3/4) |
| Lifecycle with the null-safe patch, original strict, adoption, bridge | 14/14, 6/6, 1/1, 1/1 |
| Combined real Codex and Claude, direct and managed, early and late | 8/8. First prompt lists the tool, calls it once and returns. Late Codex is refused on both attempts. Late Claude is accepted. |

## Remaining limits

- **Live Dev acceptance is pending.** It needs unmodified T3, a released Handroll and refreshed machines.
- **Adopted clients never negotiate resume or load.** After a broker restart, a changed declaration is refused (`turn_running`, then `cannot_reopen`) until a fresh open; it is not reconciled in place.
- **Confirmation only covers connects.** The 15 s window bounds the connect check, not the whole setup RPC. Adapters that start servers lazily are refused.
- **srt is disabled, not supported.**
- **The client-facing wait has no deadline of its own.** Calls end on teardown, or at the 30-minute deadline on the bridge side.
- **Shared-participant consent** remains Cliff's decision.
