# Nori Cloud · What reaches the broker?

**Both repairs pass local verification.** The same inputs exposed both issues on the parent pair. Each head is one commit above its reviewed parent.

| PR | Verified commit | GitHub CI | Scoped verdict |
|---|---|---|---|
| Handroll #39 | `f7a02bc2bbb70a7778065de382b7d1aff964309c` | No checks reported | Pass |
| Sessions #3721 | `a18819fbcd58b9dbcf11608ff1cb798a25e0e98f` | No checks reported | Pass |
| Registry #323 | `fe62b65bf2343a667b44d4c935350f13906560f5` | 1/1 passed | Pass with wording notes |

[CI records](ci.json) · [Observed outcomes](observations.json) · [Test names](suites.txt) · [Repeat locally](repeat.md)

## What changed

| Local observation | #38 + #3720 | #39 + #3721 |
|---|---:|---:|
| Setup and recovery frames carrying synthetic declaration markers | 18/18 | **0/18** |
| Unsupported-only setups refused with forwarding on | 0/15 | **15/15** |
| Same setups accepted with forwarding off | 15/15 | 15/15 |
| Calls to the supplier during another participant’s turn after reconnect | 1 | 1 |

The [Cloud router](https://github.com/tilework-tech/nori-handroll/blob/f7a02bc2bbb70a7778065de382b7d1aff964309c/crates/nori-acp-router/src/remote/cloud.rs#L485-L520) sent exactly `type`, `name` and `serverId` for ACP. Other entries carried only `type`, including inferred `stdio`. Commands, arguments, environment, URLs, headers and server metadata stayed local. We compared every declaration on new, load, resume and three automatic resumes with the setting unset, `0` and `1`. The receiver was a loopback peer.

## One shared turn on the repaired pair

```mermaid
sequenceDiagram
    participant S as Supplier via Handroll
    participant B as Local Nori broker
    participant H as Inert harness
    participant P as Authorized participant
    S->>B: Opt in and offer ACP plus stdio, HTTP and SSE
    B->>H: Install t3-code alone
    Note over S,B: Drop the idle socket
    S->>B: Reconnect and resume with reduced entries
    P->>B: Prompt without offering tools
    B->>H: Start turn
    H->>B: List tools and call echo
    B->>S: One echo request
    S-->>B: Synthetic answer
    B-->>H: Answer received
    B-->>P: Turn complete, zero tool callbacks
    S->>B: Relaunch with forwarding off and load again
    Note over S,H: Chat completes, old route offline, zero supplier callbacks
```

The [broker](https://github.com/tilework-tech/nori-sessions/blob/a18819fbcd58b9dbcf11608ff1cb798a25e0e98f/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L170-L196) refused stdio, HTTP, SSE, an unknown type and a combined stdio/HTTP/SSE list on each of new, load and resume. Every refusal returned `-32602`, the server count, the required ACP type and guidance to unset `NORI_CLOUD_FORWARD_MCP`. No additional machine acquisition or MCP callback occurred. Empty lists succeeded. Unset and `0` completed chat without tools. A client’s own explicit opt-in still worked with `0`.

## Contract and limits

- [Registry lines 362–388](https://github.com/tilework-tech/nori-monorepo/blob/fe62b65bf2343a667b44d4c935350f13906560f5/docs/acp-extensions.md#L362-L388) correctly describe the provisional mixed-list behavior. Only ACP ran. We saw no skip notice. Cliff retains that policy decision.
- The [proxy guide](https://github.com/tilework-tech/nori-sessions/blob/a18819fbcd58b9dbcf11608ff1cb798a25e0e98f/broker/server/src/nori-acp-middleman/proxy/docs.md#L139) explicitly covers direct clients. The registry scopes filtering to Handroll but leaves the direct path implicit. Suggested wording follows. **With forwarding enabled, Nori rejects a nonempty list that offers no ACP server. An empty list is valid. Direct clients send their declarations to the broker in full unless they reduce them locally.** Both direct WebSocket controls delivered full synthetic entries to the broker. Their markers stayed out of replies and captured logs.
- 38 Handroll and 111 Sessions tests passed. GitHub check runs and PR rollups agreed. Both code PRs target `feat/mcp-forwarding-opt-in`, outside their CI workflows’ PR base filters. No parent checks counted.
- The tests used the public router library, local broker transport, scripted harness and T3 Code v0.1.16 connection dialect. They did not exercise a packaged release, real T3 UI, hosted authentication or hosted acceptance.
