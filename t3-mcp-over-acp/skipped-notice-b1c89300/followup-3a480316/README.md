# Follow-up: notice repeats (Sessions `3a480316`)

Follows the [independent review](../../independent-notice-b1c89300/README.md) of `b1c89300`. All data is synthetic.

## What the reviewer saw in unmodified T3 Code v0.1.16 (their screenshots)

| | |
|---|---|
| First turn: one info row; the second turn after automatic reconnect is quiet | ![](../../independent-notice-b1c89300/expanded.png) |
| Reopened after T3 restarted: the row is still in T3's own history | ![](../../independent-notice-b1c89300/restart.png) |
| Next prompt after the reopen: a second row (fixed here) | ![](../../independent-notice-b1c89300/third.png) |
| T3's own HTTP warning beside the broker's row | ![](../../independent-notice-b1c89300/http-both.png) |
| Forwarding off: no row | ![](../../independent-notice-b1c89300/off.png) |

## Change

- **Checked at delivery too:** what the person was already told is checked again when the notice is delivered, not only when it is offered. A second attachment of the same person that was owed the same set stays quiet.
- **Survives close:** the "already told" record is kept apart from the conversation's live routes. A clean close and reopen (T3 sends `session/close`, then `session/load`) no longer clears it.
- **Bounded:** it is in memory and holds the 4,096 most recent person and conversation pairs. A broker restart, or a pair dropped from that record, may show it once more on the next turn. No permanent storage was added.
- **Wording:** the registry and docs now say Nori leaves the notice out of stored history and replay, while the supplier's app may save it.

## Tests

The reviewer's three lifecycle cases (drop, close, overlap) are ported into `mcp-over-acp.test.ts`.

| Run | Result |
|---|---|
| [`red.txt`](red.txt): the 3 cases on `b1c89300` | drop passes; close and overlap fail (1 notice to the second attachment) |
| [`green.txt`](green.txt): all 17 notice tests on `3a480316` | 17 pass |
| [`three-file.txt`](three-file.txt): the reviewer's three-file command | 128 pass (their 125 + 3) |
| [`full-suite-summary.txt`](full-suite-summary.txt): full broker suite | 42,346 pass, 0 fail |

Not re-run: the live T3 + Handroll local loop. Only the broker's "already told" record changed.

```mermaid
flowchart LR
  O[offer at setup] -->|set already told| Q[quiet]
  O --> P[owed to this attachment]
  P --> T[own next turn]
  T -->|told since by another attachment| Q
  T --> N[notice, record told set]
```
