# Independent MCP-over-ACP retest · 9f52604b

**Request changes on both PRs.** All four original regressions now pass. One handoff case remains. When a different attachment of the same principal declares the same server name and ID during an open, it can receive previously queued discovery or a tool invocation. Closing the old attachment after the new declaration still allows delivery. Each request settled once. No duplicate execution was observed.

| PR | Verified head | GitHub checks | Verdict |
|---|---|---|---|
| Sessions #3717 | `9f52604b30d7bdf2ae91c7f59f30de53f204bf72` | 18/18 | Request changes. Cancel the old attachment’s outstanding work when the holder changes. |
| Extension registry #321 | `75ae56f3d8c0350b47e25066060cd4e19e266802` | 1/1 | Request changes. The guarantee on queued requests exceeds the implementation. Keep it as the acceptance criterion and verify it after the fix. |

Both PRs were open at the specified heads at the [CI check](ci.json). This is an independent synthetic review. No product changes, live Dev, T3 desktop, deployment, merge or shared-consent decision.

## Reproduced blocker

Two connections, A and B, use distinct client IDs for **one** authenticated synthetic principal. B first attaches without tools. A has initialized a worker link, changes its client server ID to `second`, and holds the resulting client-side `mcp/connect` open. The worker sends request 2 (`tools/list`) and request 3 (a second list or an inert `synthetic_echo` call). Both have arrived on the worker stream. Neither peer has seen either operation. B now declares the same server name. The table shows what happened before a separate fresh discovery.

| Sequence | Request 2 | Request 3 | Old operations reaching B | Verdict |
|---|---|---|---:|---|
| B takes the same ID, A stays open | Pending at 250 ms, then −32000 when A replies | Pending at 250 ms, then success | 1 | Fail |
| B takes the same ID, then A closes | −32000 | Success before A replies | 1 | Fail |
| A closes, then B takes the same ID | −32000 | −32000 | 0 | Pass |
| B takes a different ID | −32000 | −32000 | 0 | Pass |

Both failing orderings reproduced with **both** kinds of request 3. In [run 1](new-final1.txt) lines 113 and 164, `replacementTraffic` contains `tools/call` and the worker gets success. `beforeFresh` counts requests at A and B before the control. The late connection was disconnected unused. The fresh list then succeeded once at B in every case. The tests count response frames by ID at 250 ms, after releasing A and after fresh discovery. The list and call are separate trials.

The [old head](old-final.txt) passed 3/10 extended cases. The current head passed 6/10 in each of [run 1](new-final1.txt), [run 2](new-final2.txt) and [run 3](new-final3.txt). The [additional control](barrier.txt) replaced the 100 ms scheduling delay with an acknowledged connect and disconnect on a separate worker link before the handoff. All four current runs produced identical JSON rows. The fault predates this revision.

**Source and repair.** In `broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts:365–371`, staging replaces the holder but releases its links only for an ID change. At 601–617, closing A after that switch can reject A's opening waiter while the holder is B and there is no established client side. That path misses the generation change at 1029–1051. The queued request still passes the validity check at 778–795 and opens on B at 889–901. End the previous attachment's work when its identity changes even if the ID stays constant. Ensure both old requests get exactly one `-32000` promptly, discard late answers, and permit only fresh work to open on B. Retain the close-first and different-ID controls.

https://github.com/tilework-tech/nori-sessions/blob/9f52604b30d7bdf2ae91c7f59f30de53f204bf72/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L365-L371

**Registry.** Lines 389–397 explicitly cover a client closing and queued requests never reaching a replacement. The second row directly contradicts that claim. The first row also needs an explicit rule for a change of holder without a close. The pin, connection fields, optional attribution and correlation at 346–378 agree with the [original T3 Code v0.1.16 contract](../independent-review/README.md#contract-checked-against-t3-code-v0116) and [loopback checks](sdk.txt). The recovery description at 380–387 agrees with `bootstrap/scripts/sprite-acp-bridge/mcp-over-acp.ts:171–190,250–271` and the [bridge suite](pinned.txt). An unknown-link response to a running server’s request triggers a new connection and handshake. The original call fails and is never resent. A [socket gap](bridge.txt) is distinct. A pending call was still waiting at 500 ms and failed once on broker replacement.

https://github.com/tilework-tech/nori-monorepo/blob/75ae56f3d8c0350b47e25066060cd4e19e266802/docs/acp-extensions.md#L389-L397

## Original four assertions

The [unchanged eight-case probe](../independent-retest-8365bb8e/probe.ts) from proof commit `aef39e371e2cad555a2c7d6c08252a4fc0cedd7f` used the same synthetic peers on both revisions. [Old product](previous.txt) passed 4/8. [New product](current.txt) passed 8/8.

| Assertion | 8365bb8e | 9f52604b |
|---|---|---|
| Retry A alone after partial A+B refusal without reconnect | Accepted, stale link −32002 | Refused −32603, stale link −32002, zero client traffic |
| A disconnects before B connects | Accepted with B alone | Refused −32603 |
| Two lists during open, worker disconnects | −32000, success | Both −32000 once, zero delivery |
| Two lists during open, ID rotates | −32000, success | Both −32000 once, zero delivery |

- With a fresh worker connection, retry and discovery succeeded. Both retry branches also passed on the new product at the [default 15-second confirmation deadline](default.txt). The standard fixture uses 300 ms.
- The additional installation controls in [run 1](new-final1.txt) show discovery on both links at success. When both connected and A exited before the setup reply, the new broker refused setup and the surviving link returned −32002. The old broker accepted it. See `proxy/mcp-over-acp.ts:404–412,473–494,500–536`.
- Already-forwarded requests in both directions failed once on disconnect, rotation and close. Releasing delayed answers produced no additional responses.
- [Native fixture attempt](currentNative.txt) stopped in Python before any tests ran. The new test fixture already implements `delayAt` at lines 342–343. The old launcher's exact-text substitution requires the previous expression. The paired comparison uses the pinned `8365bb8ea3b96c91a26b35bca124b11821e3270a` fixture for both products. The new broker source and all original assertions are unchanged. The new revision’s own [56 tests](pinned.txt) ran directly and passed.

## First prompt and scope

| Real adapter | Direct | Managed Nori host |
|---|---|---|
| [Codex](codex.txt) | Listed, 1 call, result received, end_turn | Listed, 1 call, result received, end_turn |
| [Claude](claude.txt) | Listed, 1 call, result received, end_turn | Listed, 1 call, result received, end_turn |

All four runs put `t3-code` on the first `session/new`. The client received `tools/list` and one `tools/call` naming `echo`. The loopback model saw the tool and subsequently received `fixture-answer` as a tool result. Claude used deferred discovery. The combined tests use the real broker routing, worker tunnel, shim and adapter processes with synthetic machine acquisition, T3-style client, permissions and model. The handoff cases use scripted SDK peers. The [six strict checks](sdk.txt) include loopback negotiation down to ACP v1 and first-notification recovery. Shared-participant consent is separate from this same-principal handoff. No live acceptance, hosted worker, other adapter, Handroll or late-adapter retest is implied.

[Reproduction steps and fixture hashes](REPRODUCE.md) · [Extended cases](extra.ts) · [Launcher](extra.sh) · [Worker round-trip control](barrier.sh)
