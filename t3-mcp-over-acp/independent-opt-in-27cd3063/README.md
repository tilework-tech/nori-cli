# Nori Cloud · Who can offer tools to a conversation?

**Supplier opt-in works across the three patches. The original clear-rejection requirement remains unmet.** An authorized participant can use a tool offered by another participant. The supplier controls availability through the connection.

| Patch | Reviewed head | GitHub CI | Verdict |
|---|---|---|---|
| Sessions #3720 | `27cd3063afcd5799587b2234dcdafc7baafd2787` | No checks reported | Pass for consent and chat. Fail for clear rejection |
| Handroll #38 | `6784e34c8750fea1aec5fd531e20fd0d5acab205` | No checks reported | Pass for the Cloud setting and reconnect |
| Registry #322 | `c5946af2f9ff9d84cb0a3273e406ffc835c2f142` | 1/1 passed | Pass as a description of the revised policy |

[CI snapshot](ci.json) · [Test names and totals](suites.txt) · [Observed behavior](observations.json) · [Repeat locally](repeat.md)

The three direct parents matched #3717, #37 and #321 respectively. GitHub check runs and PR rollups agreed. The Sessions and Handroll CI workflows restrict PR base branches to main or, in Sessions, also self-host branches. Both target `feat/mcp-over-acp`. Neither inherits parent CI. The separate legacy Sessions status API returned 403.

## One conversation, two connector launches

```mermaid
sequenceDiagram
    participant S as Supplier
    participant H as Handroll Cloud
    participant N as Nori broker
    participant W as Inert harness
    S->>H: Start with ACP and forwarding enabled
    H->>N: Initialize with opt-in
    N-->>H: ACP available and opt-in granted
    H->>N: Offer t3-code plus local and remote entries
    N->>W: Install t3-code alone
    W->>N: Discover and call echo
    N->>H: One call
    H-->>N: Synthetic answer
    N-->>W: Answer delivered
    S->>H: Stop and restart with forwarding off
    H->>N: Initialize without key and load same conversation
    N-->>H: ACP unavailable for tools
    W->>N: Try previous route
    N-->>W: Offline, zero supplier callbacks
    W-->>N: Chat turn completed
```

The patched router and local broker negotiated ACP 2 down to 1. With no key, unset and `0` both completed chat with zero servers and zero calls. With `1`, the harness listed `echo`, called it once and received its answer. Restarting with `0` left an offline route on the running harness. The call returned `-32000`, no MCP frame reached the new client and the second prompt completed. The separate [shared-turn test](https://github.com/tilework-tech/nori-sessions/blob/27cd3063afcd5799587b2234dcdafc7baafd2787/broker/server/test/features/acp-middleman/mcp-over-acp.test.ts#L618-L656) exercised an authorized second principal, one supplier call, and zero callbacks to the prompter.

**Scope.** [Handroll reads the environment once](https://github.com/tilework-tech/nori-handroll/blob/6784e34c8750fea1aec5fd531e20fd0d5acab205/crates/nori-acp-router/src/lib.rs#L194-L223) for the Cloud process. Set `NORI_CLOUD_TRANSPORT=acp` and `NORI_CLOUD_FORWARD_MCP=1` only on the intended client launch. All conversations on that connector share the choice. Two attached conversations resumed on a replacement socket with the original choice. To stop sharing, close the supplying connection and restart without opt-in. A separate opted-in attachment can still supply its tools. Setting `0` suppresses injection. It preserves a client's own explicit Boolean true in [either metadata location](https://github.com/tilework-tech/nori-sessions/blob/27cd3063afcd5799587b2234dcdafc7baafd2787/broker/server/src/nori-acp-middleman/proxy/agent.ts#L454-L479). Invalid settings and enabling on legacy transport produced actionable errors.

## Contract decision before acceptance

**Zero of nine unsupported-only requests were refused.** We sent stdio, HTTP and SSE separately with forwarding on, across new, load and resume. Every setup succeeded, installed nothing and produced no skip notice. Mixed lists also succeeded. [The parser](https://github.com/tilework-tech/nori-sessions/blob/27cd3063afcd5799587b2234dcdafc7baafd2787/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L92-L123) silently skips every other type and rejects malformed or duplicate ACP entries with `-32602`. The [registry](https://github.com/tilework-tech/nori-monorepo/blob/c5946af2f9ff9d84cb0a3273e406ffc835c2f142/docs/acp-extensions.md#L362-L382) accurately records skipping. Agree explicitly on that change or retain the original refusal requirement. I recommend keeping automatic fallback compatible and surfacing a sanitized notice in a channel the supplier sees. Example wording follows.

> Nori Cloud skipped 3 servers. Only ACP tools can run through this connection. Anyone who can prompt this conversation can use the tools you share.

**Why it matters for T3 Code v0.1.16.** With an MCP session, the [runtime](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/packages/provider-acp/src/server/AcpSessionRuntime.ts#L2411-L2429) selects ACP when offered and otherwise falls back to stdio on this path. The [adapter](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/packages/provider-acp/src/server/adapter.ts#L1290-L1379) can add command and gateway servers alongside the built-in tool. Without an MCP session lists can be empty, so qualify “always” in the registry. Blanket rejection breaks automatic fallback or mixed lists. T3's [HTTP warning](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/packages/provider-acp/src/server/adapter.ts#L7040-L7076) does not explain the skipped commands. The [v1 schema](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/packages/effect-acp/src/_generated/schema-v1.gen.ts#L6982-L7103) expects stdio support. Cloud implements a restricted subset. SSE was a synthetic protocol control.

**Data boundary.** Synthetic environment and header markers arrived at a loopback broker receiver during both initial setup and resume, even with forwarding off. [The connector](https://github.com/tilework-tech/nori-handroll/blob/6784e34c8750fea1aec5fd531e20fd0d5acab205/crates/nori-acp-router/src/remote/cloud/recovery.rs#L150-L164) retains declarations to resume them. No markers appeared in tested replies, harness setup, captured logs, transcript storage or replay. No unsupported server ran. Clarify the [proxy guide](https://github.com/tilework-tech/nori-sessions/blob/27cd3063afcd5799587b2234dcdafc7baafd2787/broker/server/src/nori-acp-middleman/proxy/docs.md#L138-L139) to say filtering occurs at the broker. If local-only credentials are required, remove those entries before sending and caching.

## Release boundary

1. **Keep the parent broker out of standalone rollout.** With released Handroll next and no opt-in, the parent accepted an ACP-only declaration and delivered a call. It rejected the mixed list. Ship Sessions with the gate included before enabling the feature.
2. **Ship the connector containing #38 next.** Stable `0.86.1` used the legacy Cloud endpoint. Released `0.86.1-next.1` used Cloud ACP but ignored the new variable. Against #3720 it completed chat and forwarded only when the client supplied the key itself. Unmodified T3 needs the updated connector to inject it.
3. **Verify the actual grant.** Before sign-in [Handroll predicts support](https://github.com/tilework-tech/nori-handroll/blob/6784e34c8750fea1aec5fd531e20fd0d5acab205/crates/nori-acp-router/src/remote/cloud.rs#L205-L221) and [discards a successful login handshake reply](https://github.com/tilework-tech/nori-handroll/blob/6784e34c8750fea1aec5fd531e20fd0d5acab205/crates/nori-acp-router/src/remote/cloud.rs#L354-L369). Native managed hosts decline forwarding. The prediction can differ from the grant. Correct the conflicting [router guide line 44](https://github.com/tilework-tech/nori-handroll/blob/6784e34c8750fea1aec5fd531e20fd0d5acab205/crates/nori-acp-router/docs.md#L44). This is a source-level qualification, not an observed hosted failure.

**Scope.** 90 Sessions tests and 37 Handroll tests passed. Independent probes recorded current behavior, including the rejection gap. We used a scripted harness, a synthetic client and the patched router library via its public entry point. Only the released connectors were full CLI binaries. No real T3 UI, hosted authentication, production logging, model or hosted acceptance was exercised.
