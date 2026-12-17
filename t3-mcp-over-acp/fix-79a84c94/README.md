# MCP over ACP: ownership at acceptance and connection retirement (retest `d8e2368e`)

These heads are for independent verification. Both PRs stay open. The work used only defensive local unit fixtures with inert peers and delivery and disconnect counters. There was no live probing, targeting, deployment or merge, and all data is synthetic. Earlier proof folders are unchanged.

| PR | Head | Change |
|---|---|---|
| tilework-tech/nori-sessions #3717 | `79a84c94e772f350a38278996f4176ac51527088` | One ownership and cleanup rule, below |
| tilework-tech/nori-monorepo #321 | `e2f59b5554b3d483cb84d173e2b449884b5cf243` | Keeps the no-transfer guarantee. Adds ownership from acceptance and the retirement of every issued connection exactly once. |
| tilework-tech/nori-handroll #37 | `33aae849` | Unchanged |

## The rule

- **Ownership at acceptance.** A worker request or notification belongs to the attachment that holds its route when the hub accepts it, at the link's generation at that moment. If the holder, the client `serverId` or the generation changes before it is sent, a request fails once with `-32000` and a notification is dropped. Work therefore never moves to another attachment, including in the window before the first send.
- **Every change ends the links.** A change of holder or `serverId` now ends every link on the route, whatever state it is in.
- **Issued connections are retired once.** A client connection issued while a link opens is either installed on that same generation or disconnected exactly once and never used. This holds when the `mcp/connect` answer arrives late and when the replayed handshake is interrupted.

A redeclaration by the same attachment with the same ID keeps its work. Normal reconnect and fresh calls are unchanged.

```mermaid
flowchart LR
  R[Worker request accepted] -->|bind holder H, generation g| Q[Queued on link]
  Q -->|holder still H and generation g| S[Sent to H]
  Q -->|holder or ID or generation changed| F[-32000 once, never sent]
  O[Open on H issues connection c] -->|installed at g| U[Used]
  O -->|interrupted: connect late, or handshake replay| X[mcp/disconnect c exactly once]
```

## Evidence

| Check | Result |
|---|---|
| New hub unit fixture `mcp-over-acp-hub.test.ts` at `d8e2368e` | 5 of 8 failing. The pre-dispatch takeover failed. All four interrupted-replay orderings failed (0 disconnects for the issued connection). See `red-before-fix.txt`. |
| The same fixture on this head | 8/8. The old call fails with `-32000`. The fresh call reaches only the new attachment (A/B deliveries 0/1). The issued connection gets exactly one disconnect, both before and after its late answer. |
| Repo suites | 59 + 8 + 5 pass. Full broker suite: 42234 pass, 0 fail. |
| Retest `check.sh` (d8e2368e) | 14/14 (9/14 before) |
| Retest `barrier.sh`, `extra.sh`, `probe.sh`, `edge.sh`, `adoption-routes.sh` | 10/10, 10/10, 8/8, 8/8, 4/4 |
| Null-safe lifecycle, strict, adoption, bridge | 14/14, 6/6, 1/1, 1/1 |
| Combined real Codex and Claude, direct and managed, early and late | 8/8. On the first prompt the tool is listed, called once and its result returned. |

The retest scripts patch the fixture by exact text, so they ran against this product head with the pinned `8365bb8e` fixture.

## Limitations

- **Hub-boundary scheduling only.** The hub unit cases fix the scheduling at the hub boundary. They do not show how separate ACP sockets interleave.
- **In-flight work does not follow the server.** Work accepted for an attachment fails rather than moving when another attachment takes the server.
- **Earlier limits remain:**
  - Dev acceptance is pending.
  - After a broker restart, a changed set is refused until a fresh open.
  - The 15 s confirmation covers only the connect check.
  - srt is disabled.
  - The client-facing wait has no deadline of its own.
- **Shared-turn consent** is separate and remains Cliff's decision.
