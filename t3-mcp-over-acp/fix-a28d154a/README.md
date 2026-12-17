# MCP over ACP: fixes for the independent review

Candidate heads for retest. All data is synthetic. No live service, Dev deployment, user credential or model API was used.

| PR | Head | Notes |
|---|---|---|
| tilework-tech/nori-sessions #3717 | `a28d154a441013e97e77fcdf449712006f97fbb9` | Fixes the review findings. Hold the merge until the retest passes. |
| tilework-tech/nori-monorepo #321 | `cfe94878496253aa9c6ff73d18d104a22577bd37` | Registry wording for attribution and for unknown links. Needs Cliff's approval. |
| tilework-tech/nori-handroll #37 | `33aae8492c328aa68e8e6ae9c4c532da39da0f30` | Unchanged. Left for Cliff. |

The wire contract is unchanged: the connection-based dialect from T3 Code v0.1.16 (`64fe9a63`), which is the ACP schema before `ef4613d`.

```mermaid
sequenceDiagram
  participant C as Client (T3)
  participant B as Broker /acp
  participant W as Worker bridge + shim
  participant H as Harness (Codex / Claude)
  C->>B: session/new {mcpServers:[{type:acp,name,serverId}]}
  B->>B: validate, then stage routes (conversation, principal, name)
  B->>W: first upstream session/new already carries route entries
  W->>H: acp entry rewritten to a stdio shim
  H->>W: start server during setup
  W->>B: mcp/connect (served during setup)
  B-->>C: session/new result once the install check passes
  Note over B,C: a declaring attachment closes → links disconnected, waiting calls -32000
  Note over B,W: unknown link → -32002 → bridge fails that call, then a fresh link and handshake
```

## Findings and fixes

| Review finding | Fix | Evidence |
|---|---|---|
| Codex had no tool on the first prompt, direct and managed | Routes are staged before the harness opens its first session. A resolver keyed by transcript hands each dialed client its routing, so new, load and resume carry the servers from the start. Setup callbacks are served. The before-turn reopen path is removed. | `servers on the first session the harness opens` tests. Real-adapter probe: Codex direct with servers at `session/new` exposes `echo` (`adapters-direct-after-fix.jsonl`, the `late:false` rows). |
| Changed set on a running harness, or no resume/load | The broker resumes, then waits for the harness to connect every added route. If it doesn't, the attach is refused with an actionable `-32603` and the staging is undone. A changed set during a turn is also refused. | `a reattach that adds a server … starts it succeeds`, `… cannot start it is refused clearly` |
| Unsupported environments advertised success | Native managed host advertises `acp:false` and rejects declarations with `-32602` before anything is acquired. An old bridge without `mcpOverAcp` is refused after attach and the new conversation is released. srt sets `NORI_ACP_MCP_DISABLED=1`, so its bridge reports `false`. | `unsupported-after-fix.txt`, plus the Native, old-worker and bridge-disabled tests |
| Partial close left routing to the closed attachment | `ProxySession.detach` revokes that attachment's routes in that conversation, sends `mcp/disconnect` to its links and fails its waiting calls. Reverse traffic requires the current holder. Links remember which harness client opened them. | `closing one device's session …`, `a client cannot reach the harness through a link of a session it closed`, strict case 3 |
| A rotated server ID produced duplicate names | Routes are keyed by (conversation, principal, name) with deterministic IDs. A rotation keeps the route and reopens the client side on the new `serverId`. | `a rotated server ID …`, strict case 4 |
| The first notification after a reconnect was lost | Traffic is ordered per link. A notification opens the client side (replaying the handshake) and is then delivered. | `a harness notification sent first after a reconnect …`, strict case 2 |
| Attribution | `toolCallId` is passed on notifications too and only when supplied; it is never invented. `sessionId` is documented as routing context. | Same test; registry #321 |
| Recovery risks | AcpClient answers each request exactly once. Bridge requests settle once with a deadline. They fail when the harness is relinquished (terminal close, restart, TTL, error) or when a broker that didn't resume the stream connects. An unknown link (`-32002`) triggers a fresh link and replayed handshake, and the failed call is not retried. Adopted turns route to the deterministic IDs. | Bridge `opens a fresh MCP session …` test |
| Wire-log redaction depended on a remembered-ID window | Tunnel frames carry a routing-only `logAs` summary, which every write uses: direct, buffered-while-detached and queued flush. | Bridge tunnel test (wire-log sentinel check) |

## Running the tests

The tests run from Sessions `broker/server` at `a28d154a`.

```bash
bun install --frozen-lockfile
NORI_ORG=local bun test --max-concurrency 1 ./test/features/acp-middleman/mcp-over-acp.test.ts   # 31 pass
NORI_ORG=local bun test --max-concurrency 1 ./test/fleet/acp-bridge-mcp-over-acp.test.ts        # 4 pass
bun run test                                    # full broker suite: 42157 pass, 0 fail
# the independent harness, unmodified, from ../independent-review:
STRICT=1 bash run-cases.sh "$B"                 # 6 pass, 0 fail (was 3 pass, 3 fail)
```

Files in this folder:
- `red-before-fix.txt`: the new tests on the previous head. 26 failed for behavioural reasons.
- `green-after-fix.txt`: the passing tests on this head, by name.
- `independent-strict-after-fix.txt`: the reviewer's strict harness.
- `unsupported-after-fix.txt`: the `no-reopen` and Native variants, and an old-worker variant run with an adapted copy of the reviewer's script.
- `adapters-direct-after-fix.jsonl`: the reviewer's `adapter.ts` real-adapter probe against this tunnel.
- `full-broker-suite.txt`: the full broker suite result.

## Remaining gaps

- **Managed-host probe not reproduced.** The local `nori` link was broken on this machine, so the managed-host adapter probe could not run here. The broker now uses the early setup order, which the review's own managed controls showed working for Codex and Claude. Retest it.
- **Live acceptance still pending.** That covers unmodified T3 on Dev with a released Handroll (`handroll-v0.86.1-next.1`, `NORI_CLOUD_TRANSPORT=acp`) and refreshed machines.
- **srt is disabled, not supported.**
- **Durable-client paths skip the attach-time check.** The allocate path, and resume with no machine, stage servers without the attach-time install check. Acquisition still opens the session with the servers.
- **Adopted turns after a broker restart.** The opened set is unknown, so a client that declares a different set is not reinstalled until the next open. The same set keeps working because route IDs are deterministic.
- **The client side of a link has no deadline.** A client that is attached but not answering holds that link until it detaches. Calls fail when the bridge deadline is reached; nothing is retried.
- **A client error that reuses `-32002`** would trigger a harmless fresh handshake on the worker. The call still fails once and is never retried.

## Decision for Cliff

Shared-participant consent is not decided. Today the first declaring principal's attachment serves its tools during every permitted participant's turn. Another principal cannot take over the route; their declaration under the same name is refused and logged. Cliff should decide whether permission to prompt also grants use of another participant's local tools: limit tools to the declarer's own turns, or require an explicit opt-in with a visible collision response.
