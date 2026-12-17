# Independent MCP-over-ACP retest

**Request changes on Sessions #3717. Clarify the recovery contract in registry #321 before merge.** Initial tool use now works with real Codex and Claude on both host paths. Late Codex setup can still report success with no tool, and closing a queued conversation can leave its declaring client reachable.

| PR | Tested commit | GitHub checks | Verdict |
|---|---|---|---|
| [Sessions #3717](https://github.com/tilework-tech/nori-sessions/pull/3717) | `a28d154a441013e97e77fcdf449712006f97fbb9` | 18/18 successful | Request changes |
| [Registry #321](https://github.com/tilework-tech/nori-monorepo/pull/321) | `cfe94878496253aa9c6ff73d18d104a22577bd37` | 1/1 successful | Request a narrow documentation correction |

[CI snapshot](ci.json) · [Reproduce](REPRODUCE.md) · [Binaries and hashes](versions.txt) · [Original contract and proof](../independent-review/README.md)

Synthetic verification only. No live T3, Dev, hosted worker, model service or customer traffic. I used the original ACP v1 contract and T3 Code v0.1.16 at `64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff`. The [provider](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/packages/provider-acp/src/server/AcpSessionRuntime.ts#L2411-L2429) and [effect-acp schema](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/packages/effect-acp/src/_generated/schema.gen.ts#L3041-L3081) use the connection-based dialect. The new stateless RFD is outside scope.

## First prompt and late attachment

The [combined runs](combined.txt) use the real middleman, ACP client, worker tunnel, spawned shim, adapters and CLI executables. The fixture substitutes local acquisition and an in-memory worker stream. The local model issues a namespaced Codex function call or a Claude tool request. Codex also asks for a structured review. The fixture answers only the expected inert action. The echo result is checked at the next model request, including Codex's matching call ID. The managed launcher ran `nori host --stdio` from the installed Nori 0.30.0-next.3 binary.

| Adapter | Host | Declared on creation | Added on live resume with another attachment present |
|---|---|---|---|
| Codex 0.177.3 / codex-acp 2.14.1 | Direct | Listed, called once, answer returned | First refused, retry accepted, no listing, zero calls |
| Codex | Managed | Listed, called once, answer returned | Same false success |
| Claude Code 2.1.321 / claude-agent-acp 0.102.0 | Direct | Listed, called once, answer returned | Accepted, called once, answer returned |
| Claude | Managed | Listed, called once, answer returned | Accepted, called once, answer returned |

All eight prompts ended with `end_turn`. Each fresh start sent exactly one upstream `session/new` containing `t3-code`, then `session/prompt`. Claude used deferred discovery. The [standalone controls](adapters.jsonl) isolate the adapters. Both Codex hosts accept a late resume while leaving the tool absent. Both Claude hosts use it. The first, discarded model fixture returned plain text to Codex's structured review and therefore produced a review error. The corrected runs retain that separate review step. Both adapter distribution trees matched the locked archives after applying the worker's two standard patches (`bootstrap/install-base.sh:268–276`).

```mermaid
flowchart LR
  C[SDK client and inert echo] <-->|ACP v1| B[Middleman]
  B <-->|AcpClient and local stream| T[Worker tunnel]
  T -->|stdio config| H[Direct or managed adapter]
  H <-->|MCP| S[Spawned shim]
  S <-->|Unix socket| T
  H <-->|call and result| M[Loopback model]
```

## Sessions repairs required

Paths below are relative to [broker/server](https://github.com/tilework-tech/nori-sessions/tree/a28d154a441013e97e77fcdf449712006f97fbb9/broker/server). Proxy paths refer to `src/nori-acp-middleman/proxy/`, client paths to `src/core-services/stateful/broker-transport-lifecycle/acp/` and bridge paths to `bootstrap/scripts/sprite-acp-bridge/`.

1. **Keep failed installations unconfirmed.** Both real Codex hosts timed out on the first addition with `-32603` after the default 15 seconds. Identical retry succeeded. Only one upstream resume occurred, no callback arrived and the model had no echo. Client `client.ts:640–655,660–679,743–753` caches the offered set when the RPC returns. Proxy `mcp-over-acp.ts:414,425–441` checks connects later and skips them on retry. Proxy `agent.ts:378–388` undoes staging alone. Track installation separately, roll back failed confirmation and refuse until actually installed. The [scripted silent adapter](lifecycle.txt) also accepted initial setup with zero links. Fresh setup trusts the initial RPC at client `client.ts:467–475`. Provide an explicit support check or a bounded failure signal that also accommodates lazy adapters.
2. **Enforce availability when a queued prompt acquires a worker.** On the supported worker, the first prompt had the server and discovery reached the holder. With tunneling disabled, the prompt still ran with an empty server list and no refusal. Proxy `agent.ts:503–535,671–689` stages before allocation. The delivery peer sends an empty declaration at `durable-prompts.ts:1159–1163` and the holder check at `agent.ts:372–376` skips validation. Check the staged requirements on delivery and surface a clear failure before running without them.
3. **Revoke staged declarations even before the first dial.** After durable new and ordinary close on an open socket, a second same-account attachment resumed with no declarations. The closed client received `mcp/connect` and `tools/list`. Proxy `registry.ts:1810–1834` returns when there is no live session, missing the cleanup at `registry.ts:2090`. Clear those routes on close and revoke the departing holder on attachment-only release. The original two-device close check with a running worker now passes.
4. **Handle changed declarations after adoption.** [Broker replacement](adoption.txt) added one server to a previously empty set. Load during the adopted turn and again when idle both succeeded. The harness received zero setup messages. A duplicate terminal response yielded one prompt and one terminal event. Client `client.ts:342,703–713` treats an unknown opened set as never stale, bypassing proxy `mcp-over-acp.ts:414–419`. Restore enough information to recognize changes, or refuse unverified changes until a safe reopen. A fresh worker after release did receive the changed name and ID.
5. **Reject outstanding calls on link teardown.** [Holding one inert call](lifecycle.txt) across socket loss or attachment close produced `-32000` within 250 ms. Explicit worker `mcp/disconnect` and same-holder ID rotation both sent a disconnect to the client, yet the original call remained pending at 250 ms and accepted the old link's late result. One call was seen in each case. Proxy `mcp-over-acp.ts:327–330,711–715,859–912` disconnects the link. Rejection at `:529–570` is scoped to a holder or conversation. Track outstanding work per link and reject it when that link ends, ignoring later replies.

## Additional checks and limits

- [Pinned tests](pinned.txt) passed 35/35 with 201 assertions. [Original strict checks](loopback.txt) passed 6/6. The [Handroll rerun](handroll.txt) passed 6/6, with the wire case going through the released 0.86.1-next.1 Cloud command and `NORI_CLOUD_TRANSPORT=acp`. The other five use SDK peers. Stable Cloud was outside this retest.
- [Independent lifecycle tests](lifecycle.txt) passed 7/14. Six failures cover the installation, queue, close and pending-call issues above. The seventh is the stricter reverse attribution check below. [Adoption](adoption.txt) failed its changed-set check. [Combined runs](combined.txt) passed 6/8, failing only the two Codex retries. These overlap by design. The trace files omit routine adoption logs and normalize temporary paths.
- The first roots-change notification after a client reconnect arrived after the handshake and before discovery. Rotating the ID preserved one name and reached the new ID. A worker lacking the tunnel returned `-32603` and was released. An adapter without load or resume rejected live changes twice. Native self-hosted managed mode advertised false and refused before acquisition with `-32602`. This differs from the supported Cloud managed host.
- **Attribution.** Supplied worker-side `toolCallId` survived requests and notifications. Omitted IDs remained absent. The broker supplied routing `sessionId`. Reverse requests and notifications arrived, but supplied reverse `toolCallId` was dropped at proxy `mcp-over-acp.ts:586–610`. Preserve it if the general bidirectional requirement applies. This extension goes beyond the shipped T3 envelope. Ordinary stdio carries no top-level ACP attribution.
- **Disconnect scope.** The [real bridge](bridge.txt) held a call through a 500 ms broker socket gap, then failed it once with `-32000` on replacement. No second call was observed. Transient transport loss allows stream recovery (bridge `server.ts:206–209,1313–1327,1710–1731`, five-minute default child TTL, 30-minute call deadline at `:418–421`). Prompt failure was observed for client loss and broker replacement. Immediate failure on every broker socket interruption is not guaranteed. The pinned unknown-link test failed one call and re-established the handshake without resending it.
- **Privacy.** Nine mixed declarations across new, load and resume returned `-32602`. Separate synthetic environment and header canaries were absent from errors, captured console logs, local transcript files and replay. A normal reply was positively present in storage and replay. The pinned bridge test checked argument and result sentinels in its wire log. Raw callback-only data stayed out of replay. Ordinary ACP tool updates containing input and output were replayed. The adapter controls also saw the result published as an ACP update. This is a real distinction for tool owners.
- **Consent remains a product decision.** With shared prompting authorized, the second person's turn sent discovery to the original declarer. The second participant did not take over the route. Decide whether personal tools may serve other participants' turns and how the owner grants or withdraws consent. The observed cross-participant operation was discovery. No cross-participant tool execution is claimed.

## Registry #321

[Lines 346–383](https://github.com/tilework-tech/nori-monorepo/blob/cfe94878496253aa9c6ff73d18d104a22577bd37/docs/acp-extensions.md#L346-L383) correctly pin the dialect, `serverId`, routing context and supplied worker-side message attribution. **Correct lines 372–379.** JSON-RPC request IDs are correlated locally per hop. The bridge sends method and optional params under a fresh outer ID, then restores the shim ID on reply (bridge `mcp-over-acp.ts:160–179,422–431`). Only a live shim's `mcp/message` request receiving `-32002` triggers re-handshake. Notifications get no reply and an unknown link is dropped (proxy `mcp-over-acp.ts:726–733`). Final disconnect does not reopen the closed shim (bridge `mcp-over-acp.ts:165–189,309–325`). Apply the same qualification to proxy `docs.md:143`. Its line 192 already flags the durable and adoption gaps.
