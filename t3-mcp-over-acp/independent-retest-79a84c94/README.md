# Who owns a queued MCP call?

| Review | Pinned commit | GitHub checks | Verdict |
|---|---|---|---|
| Sessions #3717 | `79a84c94e772f350a38278996f4176ac51527088` | 18/18 | Approve the two targeted request repairs. No blocking failure observed. |
| Extension registry #321 | `e2f59b5554b3d483cb84d173e2b449884b5cf243` | 1/1 | Request a wording change for cleanup. The ownership rule matches the broker. |

## Independent observations

All **72** unmodified tests at the Sessions head passed, with 344 assertions. I also ran the suites separately and repeated the eight hub cases twice more. [Results and hashes](verification.json) · [Passing cases](passed.txt) · [CI at the reviewed heads](ci.json)

| Boundary | What the tests observed |
|---|---|
| Hub, 8/8 | In three takeover timings the previous call returned `-32000`, neither peer received it and B received one fresh call. Redeclaring on A with the same ID preserved both calls in order. Four interruptions of handshake replay each produced one disconnect for A's issued ID, no old tool call, and one fresh call at B. |
| Broker with SDK peers, 59/59 | Eight held-open cases crossed list and call with four handoffs. The opening and queued requests both returned `-32000` within the test's 250 ms window. Neither peer received old work after the delayed answer. One fresh list reached B. Other tests covered reverse calls, reconnect, rollback, rotation, restart, refusal and payload hygiene. |
| Bridge with a scripted harness, 5/5 | The local bridge and stdio shim exchanged synthetic messages, reported capabilities and running routes and recovered from an unknown link without repeating the call. |

### Routing at the hub

```mermaid
sequenceDiagram
    participant W as Harness
    participant H as Broker
    participant A as First attachment
    participant B as Next attachment
    W->>H: Tool request while A holds the route
    Note over H: Save A and the link generation
    opt Reopening the client side
        H->>A: Connect
        A-->>H: Client ID
        H->>A: Replay initialize
    end
    B->>H: Declare the route
    Note over H: End the earlier generation
    H-->>W: Old request fails once
    opt A issued an unused ID
        H->>A: Attempt disconnect for that ID
    end
    W->>H: New request
    H->>B: Forward once after setup
```

This diagram describes responsibilities. The tests do not require a particular order between the error response and cleanup.

In [the broker hub](https://github.com/tilework-tech/nori-sessions/blob/79a84c94e772f350a38278996f4176ac51527088/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L779-L820), lines 364–377 and 1052–1074 invalidate every matching link on a holder or server ID change, including a link with no client side yet. Lines 785–804 capture the concrete attachment and generation before the queue and validate both before and after opening. Reverse requests require the current holder and client ID and race teardown at 674–712.

[Lines 938–1001](https://github.com/tilework-tech/nori-sessions/blob/79a84c94e772f350a38278996f4176ac51527088/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L938-L1001) funnel late connect answers and interrupted replay through the same per-opening set of retired IDs. A replay failure exits before installation. The late-answer hook at 1023–1036 handles an ID learned after cancellation.

## Registry and limits

[Registry lines 346–406](https://github.com/tilework-tech/nori-monorepo/blob/e2f59b5554b3d483cb84d173e2b449884b5cf243/docs/acp-extensions.md#L346-L406) retain ACP v1 with the T3 Code v0.1.16 connection dialect. The request ownership, fresh routing, `-32000` cancellation and separate `-32002` recovery rules agree with the reviewed code.

**Clarify lines 399–402.** “Disconnected exactly once and never used” implies confirmed closure and overlooks handshake traffic. The broker issues a single cleanup request for each retired ID within an opening and suppresses transport failure at lines 945–950. Suggested text for the registry and the corresponding Sessions proxy documentation at line 158 follows.

> If opening ends before installation, the broker sends one best-effort `mcp/disconnect` request for the client ID once it learns that ID. It never forwards tool work on that connection. Handshake messages may already have been exchanged.

- [Hub tests 151–181](https://github.com/tilework-tech/nori-sessions/blob/79a84c94e772f350a38278996f4176ac51527088/broker/server/test/features/acp-middleman/mcp-over-acp-hub.test.ts#L151-L181) check the error before releasing the held answer. Both disconnect counts occur **after** release, the second after fresh work. The counts establish one observed request, without proving when it first arrived or whether a remote resource closed.
- [Broker cases 1813–1923](https://github.com/tilework-tech/nori-sessions/blob/79a84c94e772f350a38278996f4176ac51527088/broker/server/test/features/acp-middleman/mcp-over-acp.test.ts#L1813-L1923) observe promise outcomes and deliveries. These alone cannot count duplicate wire responses. The immediate handoff test controls scheduling inside one process. Independent socket scheduling remains unverified.
- **Source-only qualification.** The proxy guide also promises that notifications are dropped on a handoff before send. Lines 850–872 check ownership before awaiting the open. Unlike the request path they lack a final check, and lines 920–925 allow reopening on a different holder. Consider the same final guard for notifications. The inert hub peer ignores notifications. No notification transfer was observed or specifically exercised during that interval.

## Why the older fixture appears

[The original launcher](../independent-retest-8365bb8e/probe.sh) takes separate product and fixture roots. Lines 10–17 select the product source, dependencies and TypeScript config from the first, and synthetic helpers and the setup prefix from the second. [The handoff wrapper](../independent-retest-d8e2368e/check.sh) adds its own cases. All five required text patterns occur once in the `8365bb8e` prefix. The current prefix already supports selecting which connection to delay and simulating early exit. Its old first-connection condition occurs zero times, so the literal patch would stop during preparation. The shared fixture directory has the same Git tree at both revisions.

The older input is justified for this launcher. It does not select an older broker. The archived results alone cannot authenticate the exact arguments used in a past invocation. My three native suites used the current files throughout.

[Implementer evidence](../fix-79a84c94/retest-check-barrier-extra-probe.txt) records 14 passing supplemental cases. I checked the eight connect/replay rows for one terminal error per old request, one retirement of the affected ID and only fresh work at B. [Adapter records](../fix-79a84c94/prior-harnesses-and-adapters.txt) show passing labels for Codex and Claude on both hosts. The JSON rows are truncated at 330 characters. The [adapter assertions](../independent-retest-a28d154a/combined.ts) require listing, one call and a returned result for successful prompts. Late refusals have a separate exit. These are supporting records, not independent adapter executions at this SHA.

## Repeat the project tests

Use a fresh Git archive of the Sessions SHA with installed broker dependencies, Bun 1.4.2 and ACP SDK 1.5.0. From `broker/server` with no dotenv files, set `TEST_HOME` and `TEST_TMP` to empty, isolated absolute directories.

```bash
env -i PATH="$PATH" HOME="$TEST_HOME" TMPDIR="$TEST_TMP" NORI_ORG=local NO_COLOR=1 \
  bun test --max-concurrency 1 \
  ./test/features/acp-middleman/mcp-over-acp-hub.test.ts \
  ./test/features/acp-middleman/mcp-over-acp.test.ts \
  ./test/fleet/acp-bridge-mcp-over-acp.test.ts
```

Only inert local peers and synthetic data were used. No historical failure run, live target, real adapter run, deployment, merge or product edit was part of this review. Hosted acceptance remains separate. Cliff retains the shared-participant consent decision.
