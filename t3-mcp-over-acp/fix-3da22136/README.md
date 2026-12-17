# MCP over ACP: lifecycle fixes after the independent retest

Candidate heads for independent retest. Merges and Dev testing stay on hold. All data is synthetic. No live service, Dev, hosted worker, credential or model API was used.

| PR | Head | Change |
|---|---|---|
| tilework-tech/nori-sessions #3717 | `3da221360b92a6b8335d39132bcbc9d973cc508d` | Lifecycle fixes listed below |
| tilework-tech/nori-monorepo #321 | `4c49072213a877df6ac6f482c8a701c7af6236ab` | Correlation and recovery wording |
| tilework-tech/nori-handroll #37 | `33aae849` | Unchanged |

The contract is unchanged: the T3 Code v0.1.16 (`64fe9a63`) connection dialect, which is the ACP schema before `ef4613d`.

```mermaid
stateDiagram-v2
  [*] --> Staged: declare (new / load / resume / queued)
  Staged --> Offered: first upstream session, or resume when the set changed
  Offered --> Verified: harness mcp/connect, or the bridge reports the route running
  Offered --> Refused: no connect within the window → client_mcp_unavailable, offer forgotten
  Refused --> Offered: identical retry offers and verifies again
  Verified --> Revoked: holder leaves or closes, rotation, conversation closed
  Revoked --> [*]: link calls fail -32000, late answers dropped
```

## Retest findings and fixes

| Retest finding | Fix | Evidence |
|---|---|---|
| 1. A failed Codex installation was accepted on retry; a silent harness was accepted at setup | A route counts as installed only once that harness client's harness connects it, or the bridge reports it running. Otherwise the broker waits for the confirmation window, then refuses and forgets the offer, so an identical retry is offered and verified again. This applies to fresh setup too. | Combined real adapters: Codex late addition is refused on both attempts, direct and managed. Tests `retrying the same addition…` and `a harness that never starts…` |
| 2. Queued prompts ran without their servers | The durable delivery is held to the conversation's declared servers. A refusal uses the Nori error `client_mcp_unavailable` (user_action), so the queue fails the prompt and tells the sender. | `a queued prompt is not run…`; retest `pre-worker old` |
| 3. Close before the first dial left the closed client reachable | Closing a conversation with no live session forgets its routes. Releasing an attachment with no live session revokes it. | `closing a conversation before any machine ran it…`; retest `close-before-dial` |
| 4. Changed declarations after adoption were neither applied nor refused | The bridge connection frame now reports `mcpRoutes` for live tunnelled servers. The adopted client is reconciled against them: a change is refused while the adopted turn runs, and reconciled by resume and verify when idle. An unknown set is refused. | Adoption unit tests; retest `adoption.sh`: busy and idle both refused, one prompt and one terminal event |
| 5. Outstanding calls survived link teardown | Waiting calls are tracked per link. A worker disconnect, a rotation, the client leaving or a close fails them with `-32000`; late answers are dropped. | `a call held on a link ends at once on…`; retest held-request cases 4/4 |
| Reverse `toolCallId` | Passed toward the harness when supplied | `a client's toolCallId…`; retest attribution case |
| Registry and docs | Per-hop ID correlation, `-32002` scope, notification drop, no reopen of closed shims, recovery wording | #321 and the repo docs |

## Results on `3da22136`

| Check | Result |
|---|---|
| New lifecycle tests on the old head | 8 broker and 1 bridge failing (`red-before-fix.txt`) |
| Repo tests | 40 + 5 pass (`green-after-fix.txt`); full broker suite 42180 pass, 0 fail |
| Retest `run.sh`, unmodified | 13/14. The remaining case crashes in the harness's `names()` helper on a resume that correctly carries no servers (`mcpServers` absent). |
| Retest `run.sh` with that helper made null-safe | 14/14, with the close-before-dial client seeing no traffic |
| Retest `adoption.sh` | Pass |
| Retest `bridge.sh` | Pass |
| Retest `combined.sh`, real Codex and Claude, direct and managed, early and late | 8/8. Early setup on all four lists, calls once and returns. Late Codex is refused twice. Late Claude is accepted and called once. |
| Original strict harness | 6/6 |

The combined runs use Codex 0.177.3 / codex-acp 2.14.1, Claude Code 2.1.321 / claude-agent-acp 0.102.0 and Nori 0.30.0-next.3, all from the worker CLI runtime.

## Remaining gaps

- **Live acceptance is still pending:** unmodified T3 on Dev with a released Handroll and refreshed machines.
- **Lazy adapters are refused.** An adapter that starts servers only on first use would be refused after the confirmation window. Real Codex and Claude start their servers eagerly.
- **srt is disabled, not supported.**
- **No client-side deadline.** A client that stays attached but never answers holds its link until it detaches, or until the bridge's 30-minute deadline fails the call.
- **No fail-fast on broker socket gaps.** A broker socket interruption that the stream recovers from does not fail calls immediately. Calls fail on client loss and on broker replacement.
- **Shared-participant consent** remains a separate decision for Cliff.
