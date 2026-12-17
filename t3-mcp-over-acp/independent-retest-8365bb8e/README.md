# Independent MCP-over-ACP retest at 8365bb8e

**Request changes on both PRs.** The original reproductions now pass. Four additional assertions failed in each of three runs. They expose two ways to accept an incomplete installation and two teardown paths that still forward queued discovery.

| PR | Tested head | GitHub checks | Verdict |
|---|---|---|---|
| [Sessions #3717](https://github.com/tilework-tech/nori-sessions/pull/3717) | `8365bb8ea3b96c91a26b35bca124b11821e3270a` | 18/18 successful | Require live installation checks and cancellation of queued requests |
| [Extension registry #321](https://github.com/tilework-tech/nori-monorepo/pull/321) | `3e91d32277308f90138479b5d91a5edbc8581cef` | 1/1 successful | Hold the unconditional teardown guarantee until Sessions honors it or document the exception |

[CI snapshot](ci.json) · [Current results](current.txt) · [Earlier revision](previous.txt) · [Repeat runs and controls](controls.txt) · [Adapter traces](adapters.txt) · [Reproduction](REPRODUCE.md)

## Remaining blockers

**1. Retrying only the first server after a partial refusal succeeds with no usable link.** A second attachment offered A and B. Only A connected. After the expected `-32603`, the client offered A alone, and the scripted worker ignored the new offer. Setup succeeded with just the original worker connect. Initialization on that link failed with `-32002`, before discovery could reach the client. Starting A anew gave two connects in total and successful discovery. Both outcomes repeated with the default 15-second installation deadline. See [retry and control](current.txt#L114-L118) and [default timing](controls.txt).

[Rollback](https://github.com/tilework-tech/nori-sessions/blob/8365bb8ea3b96c91a26b35bca124b11821e3270a/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L395-L408) removes the route and link but leaves the old link in `liveOn`. [Verification](https://github.com/tilework-tech/nori-sessions/blob/8365bb8ea3b96c91a26b35bca124b11821e3270a/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L450-L490) trusts that record for the same principal and name. Retire the installation on rollback as on [explicit disconnect](https://github.com/tilework-tech/nori-sessions/blob/8365bb8ea3b96c91a26b35bca124b11821e3270a/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L782-L796). A real bridge can recover after the failed request. This test establishes false setup confirmation, with no claim of permanent loss.

**2. Setup succeeds if A exits before B connects.** The scripted worker connected A, explicitly disconnected A and then connected B before answering setup. The broker accepted both with just B live. This also happened on the prior revision. [Trace](current.txt#L119-L121). The [confirmation watcher](https://github.com/tilework-tech/nori-sessions/blob/8365bb8ea3b96c91a26b35bca124b11821e3270a/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L494-L517) counts each first connect and never reinstates a missing route. Confirm that all required routes are live together before returning success. If one exits, await a replacement within the deadline or refuse.

**3. A second outstanding request survives teardown.** On an initialized worker link, rotate to a second server ID and hold its client connect. Send two overlapping `tools/list` requests. Once both are on the worker stream and neither has reached the client, disconnect the worker link or rotate to a third ID. In both cases request one received `-32000`. Request two opened a new connection and got a successful list **before** the held answer was released. On disconnect it reopened the second ID. On rotation it reached the third ID. The late connection was disconnected unused. [Both traces](current.txt#L128-L133) show discovery only. No tool invocation was attempted in these cases.

The [worker handler](https://github.com/tilework-tech/nori-sessions/blob/8365bb8ea3b96c91a26b35bca124b11821e3270a/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L750-L781) validates the link before [queuing the send](https://github.com/tilework-tech/nori-sessions/blob/8365bb8ea3b96c91a26b35bca124b11821e3270a/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L846-L875). [Disconnect](https://github.com/tilework-tech/nori-sessions/blob/8365bb8ea3b96c91a26b35bca124b11821e3270a/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L1014-L1026) cancels registered waiters. The second request has none yet. Cancel pending sends from the retired connection before they can reopen or move to a replacement. Verify both original request IDs receive exactly one error and no discovery callback. The [real bridge](https://github.com/tilework-tech/nori-sessions/blob/8365bb8ea3b96c91a26b35bca124b11821e3270a/broker/server/bootstrap/scripts/sprite-acp-bridge/mcp-over-acp.ts#L151-L190) permits concurrent requests. This reproduction uses SDK peers at the broker boundary.

## Comparison with the five earlier findings

The same [edge cases](../independent-retest-3da22136/edge.ts) passed 3/8 on `3da22136` and 8/8 on `8365bb8e`. The [adoption matrix](../independent-retest-3da22136/adoption-routes.sh) went from 3/4 to 4/4. The [corrected lifecycle suite](../independent-retest-3da22136/null-safe.patch) passed 14/14 on both. The new [eight probes](probe.ts) used the identical current peer fixture against both products, passing 1/8 and 4/8 respectively. [Two further runs](controls.txt) produced identical JSON outcomes on the current head.

| Behavior | Earlier revision | Current revision |
|---|---|---|
| Partial refusal | Client still received discovery | Old link rejected with `-32002`, zero callbacks. Retry gap remains |
| Rotate during connect | Used the retired connection | Held request failed with `-32000`, late connection disconnected, next list used the replacement |
| Last shim disconnect | Accepted declaration with no link | Rejected with `-32603`. Exit during setup remains a gap |
| Pending requests | Reverse calls accepted late results | Already forwarded requests settled once both ways. Queued requests remain a gap |
| Same routes reported in reverse order | Refused while busy and idle | Accepted both times, no additional setup, one original prompt and one terminal event |

The [simultaneous tests](current.txt#L122-L127) held a forward `tools/call` and reverse `roots/list` across disconnect, ID rotation and attachment close with another attachment remaining. Each request was delivered once. Each original JSON-RPC ID received one `-32000` within the 250 ms observation window. Both late success frames reached the broker. Counts remained unchanged 120 ms after releasing them. In the arrays, forward comes first and reverse second. The separate transport-loss control checks caller-visible failure.

**Fresh open confirmed.** In [one continuous synthetic restart](fresh.sh), the adopted bridge reported alpha and the client asked for beta. Both revisions refused while busy and again after idle, with the latter error instructing close and reopen. After release the broker sent only beta on a fresh upstream load, and the worker connected once. [Trace](current.txt#L64-L73). This matches [Sessions recovery documentation](https://github.com/tilework-tech/nori-sessions/blob/8365bb8ea3b96c91a26b35bca124b11821e3270a/broker/server/src/nori-acp-middleman/proxy/docs.md#L155) and the [route set comparison](https://github.com/tilework-tech/nori-sessions/blob/8365bb8ea3b96c91a26b35bca124b11821e3270a/broker/server/src/core-services/stateful/broker-transport-lifecycle/acp/client.ts#L713-L724). Bridge reports are simulated.

**Registry.** Compared with [4c490722](https://github.com/tilework-tech/nori-monorepo/blob/4c49072213a877df6ac6f482c8a701c7af6236ab/docs/acp-extensions.md#L374-L390), the [new text](https://github.com/tilework-tech/nori-monorepo/blob/3e91d32277308f90138479b5d91a5edbc8581cef/docs/acp-extensions.md#L374-L395) correctly distinguishes request IDs from notifications. Unknown-link recovery applies to a running server's failed request, with a fresh handshake and no retry of that request. Lines 389–395 promise that every outstanding request fails once. The two queued-list traces contradict that promise. The preferred fix is in Sessions.

## Adapter checks and limits

[Combined broker and adapter runs](adapters.txt) passed 8/8, including late refusal controls. On each first prompt the model saw `echo`, the declaring client received one `tools/call` for it after listing, the answer reached a subsequent model input, and the turn ended with `end_turn`. Repeated model inputs containing that answer count as one invocation.

| Host | At creation | Added to running conversation |
|---|---|---|
| Codex direct | Listed, called once, result delivered | Refused twice with `-32603`, no prompt |
| Codex managed | Listed, called once, result delivered | Refused twice with `-32603`, no prompt |
| Claude direct | Deferred discovery, one call, result delivered | Accepted on first try, one completed call |
| Claude managed | Deferred discovery, one call, result delivered | Accepted on first try, one completed call |

The [pinned broker and bridge suites](pinned.txt) passed 51/51. The [controls](controls.txt) passed 6/6 strict SDK cases plus bridge replacement and shortened deadline checks. A real shim call remained pending across a 500 ms socket gap and failed once on broker replacement. At a configured 450 ms timeout, the late reply was ignored and a fresh call succeeded. Synthetic transport header and environment sentinels stayed out of captured errors, logs, stored events and replay. Ordinary tool updates can still enter replay.

The target remains ACP v1, SDK 1.5.0 and the [T3 Code v0.1.16 connection dialect](../independent-review/README.md), with `t3-code` and `mcp/connect`, `mcp/message`, `mcp/disconnect`. Multi-server and timing cases exercise the wider advertised contract. The combined tests used real Codex 0.177.3 / codex-acp 2.14.1 and Claude Code 2.1.321 / claude-agent-acp 0.102.0, direct and through Nori 0.30.0-next.3 `host --stdio`, the shim and a loopback model. Acquisition was synthetic. No other adapters qualified here. No live T3, Dev, hosted worker or provider acceptance, Handroll rerun, deployment, merge or product edit. Shared-participant consent remains a separate decision for Cliff and the coordinator.

The evidence keeps original synthetic JSON, test outcomes and counts. It omits incidental broker logs, machine identifiers, local paths, assertion source excerpts and stack traces.
