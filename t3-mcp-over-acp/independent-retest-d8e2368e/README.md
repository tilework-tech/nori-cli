# Independent MCP-over-ACP verification · d8e2368e

**The recorded handoffs are fixed. Two boundaries still need attention.** An interrupted handshake left a client connection without a disconnect. A separate routing unit test delivered an old call to the new attachment before dispatch began. Only the latter showed a transfer, and only at the synchronous hub boundary.

| PR | Exact head | [CI](ci.json) | Verdict |
|---|---|---|---|
| Sessions #3717 | `d8e2368eebf638c0fda1e87158dac0105521c4af` | 18/18 successful | **Request changes** for cleanup and binding at queue entry. |
| Extension registry #321 | `c240051fc0785ac87f1162ffb8433ca875bab468` | 1/1 successful | **Hold for implementation alignment.** Keep the no-transfer requirement. |

## Same-principal handoff

A and B represent different attachments of the same synthetic principal. The test keeps the worker link open, holds A's second client connection, sends discovery and a second list or inert call, and confirms receipt on the worker stream with an acknowledged round trip on another link. It counts both terminal frames by original request ID and tool requests separately at A and B. A late response is released only after the first response count.

| Sequence, tested separately for both methods | Previous 9f52604b | New pending responses at 250 ms and after late reply | Old deliveries A / B | Fresh list A / B |
|---|---|---|---|---|
| B takes same ID, A stays | Second request reached B | One −32000 each | 0 / 0 | 0 / 1 |
| B takes same ID, A closes | Second request reached B | One −32000 each | 0 / 0 | 0 / 1 |
| A closes before B takes same ID | Passed | One −32000 each | 0 / 0 | 0 / 1 |
| B takes a different ID | Passed | One −32000 each | 0 / 0 | 0 / 1 |

The [previous head](baseline.txt) passed 6/10. The unchanged synchronized test passed 10/10 in [run 1](barrier1.txt), [run 2](barrier2.txt) and [run 3](barrier3.txt), including two installation controls. The [original delay variant](original.txt) passed 10/10. The same archived peer fixture was used across product revisions.

The [additional fixture](check.ts) marks old and fresh calls separately. The [new traces](combined1.txt) show one fresh call with its result and one fresh list at B, no old delivery, and an unused late connect disconnected at A. The two established duplex cases held a call already delivered to A and a reverse roots request already delivered to the worker. With or without closing A after takeover, both failed once with −32000. Both late answers were observed at ingress without a second terminal frame. Only the fresh call reached B.

Source in `broker/server/src/nori-acp-middleman/proxy/` supports this distinction. `agent.ts:359–365,396–421` stages an actual attachment object and detaches a replaced transport. `mcp-over-acp.ts:364–377` releases on a different holder or server ID before reassigning the route. Lines 607–621 and 899–910 track the opening attachment. Lines 674–712 check the reverse holder and track reverse requests. Lines 785–815 and 1056–1065 invalidate queued work and cancel outstanding requests.

## Two remaining observations

1. **Missing disconnect during handshake replay, reproduced with SDK peers.** In [lines 12, 32, 52 and 72](combined1.txt), A already answered `mcp/connect` for `client-conn-2`. The broker sent the cached `initialize` to that connection. Replacement occurred while its answer was held. Across all four orderings A saw a disconnect for its first connection only. The late initialization reply arrived, both pending worker requests failed once, and fresh work reached B once. This is missing cleanup, with no measured memory growth, stale execution or duplicate delivery in these four cases. The [previous head](combinedPrev.txt) also missed cleanup in three orderings. In the stay-open case the previous broker waited for the late answer and retired the connection but transferred queued work.

   At `mcp-over-acp.ts:943–973,984–989` the broker knows the issued ID but does not store the client until replay finishes. Teardown at 1056–1065 rejects the replay waiter and finds no established client. The rejection bypasses the later retirement check. The late-connect callback at 950 only covers a connect answer still outstanding. Retire the issued connection exactly once on interrupted replay, including when A stays attached.

https://github.com/tilework-tech/nori-sessions/blob/d8e2368eebf638c0fda1e87158dac0105521c4af/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L950-L989

2. **A call queued before the first send can move to B, reproduced only in a synchronous routing unit test.** In [line 96](combined1.txt) the harness link exists and has completed initialization. An ID change on A has retired its previous client side. On that link the public routing API accepts an inert call marked `old`. B takes over the same ID synchronously before the queued send runs. Both `old` and the subsequent `fresh` succeeded once at B. A received neither. The previous head also exhibits this result. [Controls at lines 124–128](combined1.txt) show that yielding one microtask first or retaining an already-open client side cancels the old work on the new head. Redeclaring on the same attachment with the same ID preserves both calls at A.

   At `mcp-over-acp.ts:785–799,883–885,895–902`, dispatch is deferred and selects the then-current holder. Lines 1040–1047 skip invalidation if there is no client and no open in progress. Invalidate queued work at holder change even in this interval, or bind it to the declaring attachment and generation at receipt. The test uses the real hub with inert transports and counts deliveries and promise outcomes. It does not establish this scheduling on separate ACP sockets or count wire responses for that unit case.

https://github.com/tilework-tech/nori-sessions/blob/d8e2368eebf638c0fda1e87158dac0105521c4af/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L1040-L1066

The extended suite passed 5/14 on the previous head and 9/14 on the new head. [Run 1](combined1.txt), [run 2](combined2.txt) and [run 3](combined3.txt) had identical JSON rows. [Extending the final SDK observation from 100 ms to 1.5 s](extendedWait.txt) left the rows unchanged. The five failures comprise four disconnect assertions and one unit-only transfer.

## Registry and compatibility

The registry at lines 346–378 and 401–405 retains ACP v1 with the [T3 Code v0.1.16 connection dialect](../independent-review/README.md#contract-checked-against-t3-code-v0116), client-issued connection IDs and optional attribution. Lines 389–399 explicitly cover same-ID takeover, one −32000 per outstanding request in both directions, no queued transfer and fresh routing to the new attachment. This matches every recorded held-open and established case. The broader no-transfer statement exceeds the observed hub behavior before dispatch. The final sentence about openings after ID replacement does not directly cover a connection issued before takeover whose handshake is still replaying. Keep the guarantee and verify both edges before treating it as implemented.

https://github.com/tilework-tech/nori-monorepo/blob/c240051fc0785ac87f1162ffb8433ca875bab468/docs/acp-extensions.md#L389-L399

- [Product tests](pinned.txt) passed 64/64, including both broker and bridge suites, queued prompts, refusals, adoption, rotation and synthetic privacy checks. [Lifecycle](lifecycle.txt) passed 8/8. [Strict SDK cases](sdk.txt) passed 6/6, including negotiation to v1, notification recovery and replay. The [socket-gap control](bridge.txt) passed 1/1. The pending request was still waiting at 500 ms and failed once on broker replacement.
- [Codex](codex.txt) and [Claude](claude.txt) passed on direct and managed Nori hosts. All four had `t3-code` on the first `session/new`, listed `echo`, made one observed call and returned its result to the loopback model before `end_turn`. Claude used deferred discovery. The adapters, CLI, tunnel, shim and broker routing were real. Machine allocation, clients, permission responses and model were synthetic.
- Scope is local verification only. No live T3 or Dev acceptance, shared-turn consent decision, new Handroll run, late-adapter matrix, deployment, merge or product edits.

[Reproduction instructions](REPRODUCE.md) · [Exit codes](exits.txt) · [Launcher](check.sh)
