# MCP over ACP: notification ownership after an open, and cleanup wording (review `79a84c94`)

This follows up the independent review at `79a84c94`, which approved the targeted request repairs. These heads are for verification, and both PRs stay open. Only local inert unit tests and synthetic data were used: no live probing, real-adapter run, deployment or merge. Earlier proof folders are unchanged.

| PR | Head | Change |
|---|---|---|
| tilework-tech/nori-sessions #3717 | `aff3bf96f5d476f10ad3a11e998e8709f34d5a7e` | Final ownership check for notifications. Corrected proxy docs. |
| tilework-tech/nori-monorepo #321 | `47b6c90702bbe1c924b1d607d93828b90be2fa63` | Best-effort cleanup wording. Drop-on-handoff rule for notifications. |

## Notification ownership

The reviewer raised a source-only concern: the request path rechecks ownership after an open, but the notification path did not. A local test confirmed it. When B takes the server in the short gap between A's open finishing and the notification's sender resuming, the stale notification reached B at 5 microtasks, or reached A after the handoff at 6. The notification path now checks the owning attachment and link generation again once the open settles, and drops the notification if either changed. A `notifications/initialized` that is dropped still marks the handshake as done, so the next holder gets it replayed.

```mermaid
flowchart TD
  N[Harness notification accepted<br/>owner A, generation g] --> P{owner and g still current?}
  P -- no --> X[Drop]
  P -- yes --> O[Open client side if needed]
  O --> F{owner and g still current<br/>and opened on A?}
  F -- no --> X
  F -- yes --> S[Send to A once]
```

## Cleanup wording

The registry and the proxy docs now describe an uninstalled client connection accurately:

- When an open ends before installation (a late `mcp/connect` answer, or an interrupted handshake replay), the broker sends one best-effort `mcp/disconnect` once it learns the client connection ID.
- The broker does not confirm that the client closed the connection.
- Handshake messages may already have been exchanged on that connection.
- No tool work is ever sent on it.

## Evidence

| Check | Result |
|---|---|
| New hub notification tests at `79a84c94` | 2 of 9 failing (handoff 5 and 6 microtasks after the open). See `red-before-fix.txt`. |
| Same tests on this head | 9/9. The stale notification never reaches the new attachment. It reaches the old one only if sent before the handoff, and then once. A fresh notification reaches the new attachment once. An attachment that redeclares keeps its notification. |
| Reviewer's three-file command | 81/81, 372 assertions (the reviewer's 72 plus 9 new) |
| Full broker suite | 42252 pass, 0 fail |

## Limitations

- **Scheduling coverage.** The microtask cases fix scheduling inside one process. They do not show how separate ACP sockets interleave.
- **What cleanup does not cover.** Cleanup is best effort, and remote closure is not confirmed.
- **No new adapter or broader harness runs.** Real adapters and the broader retest harnesses were not rerun for this narrow change. The earlier first-prompt evidence stands for request and setup behavior, which is unchanged.
- **Earlier limits remain:**
  - Dev acceptance is pending.
  - After a broker restart, a changed set is refused until a fresh open.
  - The 15 s confirmation covers only the connect check.
  - srt is disabled.
  - The client-facing wait has no deadline of its own.
- **Shared-participant consent** remains Cliff's decision.
