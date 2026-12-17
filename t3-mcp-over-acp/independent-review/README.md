# Independent review of MCP over ACP for Nori Cloud

**Hold Sessions.** On an ordinary first prompt, Codex returned success with no client tool through both host paths. An attachment that had closed its session still received discovery traffic during another attachment's turn. Neither condition is covered by green PR checks.

| PR | Reviewed commit | Verdict | GitHub checks |
|---|---|---|---|
| tilework-tech/nori-sessions #3717 | `2748ff3ff8153406ad6e69f3ac65d1f9dc258016` | Request changes | 18 passed |
| tilework-tech/nori-handroll #37 | `33aae8492c328aa68e8e6ae9c4c532da39da0f30` | Approve the tests and documentation for the opt-in transport | 8 passed |
| tilework-tech/nori-monorepo #321 | `ad7448d7345e99d64f4a6b34b3aca07e86f10eff` | Dialect correct. Clarify the attribution guarantee before merge. | 1 passed |

[ci.json](ci.json) records the UTC observation, open heads and individual checks. I used the supplied contract, source, locked dependencies and isolated exercises. I did not use PR commentary or existing proof. No live service, user credentials, model API, deployment or fresh Handroll build was used for functional testing. All principals, tool names beyond the built-in server, prompts and answers in the exercises are synthetic.

```mermaid
flowchart LR
    C["Client serving t3-code"] <--> H["Handroll Cloud ACP"]
    H <--> B["/acp broker and route owner"]
    B <-->|"opaque route and link"| W["Worker bridge"]
    W <-->|"Unix socket"| S["Bun shim"]
    S <-->|"stdio MCP"| A["Codex or Claude"]
    W -->|"ACP setup, direct or managed"| A
```

The real transport and broker were tested together with a simulated worker. The real worker tunnel, shim, hosts and adapters were exercised separately with a scripted broker and local model responses. The diagram connects those observations. Live acceptance remains separate.

## Contract checked against T3 Code v0.1.16

Source pin for pingdotgg/t3code is `64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff`. Under `packages/provider-acp/src/server/`, see `AcpSessionRuntime.ts:2361–2428,2501–2544`, `adapter.ts:1333–1378,9938–9990` and `mcpOverAcpBridge.ts:238–297`. Under `packages/effect-acp/src/`, see `client.ts:694–724`, `rpc.ts:332–348,400–407` and `_generated/schema.gen.ts:1462–1467,3041–3155`.

* T3 offers version 2 with both generations of info and capability fields. Negotiation down to 1 worked. The built-in declaration uses `{type:"acp", name:"t3-code", serverId:"t3-code"}`. Additional local stdio entries can make the entire setup invalid for Cloud. The mixed rejection is intentional.
* The client answers `mcp/connect {serverId}` with its own `connectionId`. Both directions carry `mcp/message {connectionId, method, params?}`. An outer request receives the inner result or JSON-RPC error directly. Notifications omit the outer ID. The client answers `mcp/disconnect` with `{}`. These handlers ignore the extra attribution fields.
* **Monorepo #321.** `docs/acp-extensions.md:346–375` correctly distinguishes the pre-`ef4613d` connection schema, the `id` prose in `c1ae9fc` and the actual `serverId` field. The later request-scoped carrier in `_generated/schema-v1.gen.ts:4732–4781,6748–6778` would break this peer. Keep the pin. At lines 367–369 describe `sessionId` as broker-added routing context on client-bound messages. Limit `toolCallId` to worker requests that explicitly supply it, pending the notification fix. Ordinary stdio does not supply an ACP tool-call ID. Later optional request attribution does not define these fields on every historical envelope.

## Sessions #3717

Paths below start at `broker/server/`. For brevity, `P` means `src/nori-acp-middleman/proxy`, `T` means `src/core-services/stateful/broker-transport-lifecycle`, `W` means `bootstrap/scripts/sprite-acp-bridge` and `S` means `src/core-services/sessions`.

### 1. Blocking first-prompt failure on Codex

[adapters.jsonl](adapters.jsonl) compares the same tool and first prompt with two orders of setup. Every setup succeeded and all eight prompts returned `end_turn`. The model column is observed at the loopback provider boundary.

| Host | Server present at upstream new, control | Empty new, then resume with server, broker order |
|---|---|---|
| Codex direct | Discovery and echo available to model | No shim connection, discovery or echo |
| Codex managed | Discovery and echo available to model | No shim connection, discovery or echo |
| Claude direct | ToolSearch, echo called once, answer received | Same |
| Claude managed | ToolSearch, echo called once, answer received | Same |

* `P/agent.ts:466–470,492–526,596–604` declares after setup. `P/registry.ts:1407,1479–1491` and `P/session.ts:462–465` bind the upstream after acquisition. `S/acquire.ts:2071–2111,2554,2578–2604` can already have opened or restored a session. `P/session.ts:1055–1064,1605–1619` tries resume, else load, for a changed set before a prompt. `T/acp/client.ts:632–647,710–726` treats successful setup as installation. The unchanged set will then look current.
* The pinned Codex adapter builds a config for resume but can fall back to reading an unmaterialized live thread by ID without applying new configuration (`codex-acp/dist/index.js:39445–39512,39802–39805`). This explains why resume success is insufficient. The test observes the outcome without instrumenting the adapter's internal branch. Claude recreates a query on changed server configuration and converts the stdio entries (`claude-agent-acp/dist/acp-agent.js:8955–8993,9090–9112`).
* **Repair before merge.** Authorize the attachment and stage its routes before the first upstream new/load/resume, including restored sessions. Allow callbacks during setup and roll back on failure. For already-running sessions use a supported refresh, preserve the current model and controls, and surface a safe error when installation cannot be established. Add a first-prompt test at the model boundary for each host and adapter. The Codex control measures discovery only. It does not establish successful Codex tool execution.

### 2. Capability and unsupported environments

`P/agent.ts:192–203` and `src/environment.ts:84–86` give a fixed answer except on Native self-host managed host. The worker reports a listening socket (`W/server.ts:1395`). `T/acp/client.ts:686–689,710–712` yields an empty installable set on older workers. `P/session.ts:1055–1064` also allows the turn through when neither resume nor load exists. In [broker.jsonl](broker.jsonl), both fixtures advertised true, accepted setup and ended normally with no installed tools or client-facing explanation. The Native fixture advertised false but accepted an explicit declaration anyway. Native self-host is separate from a managed host behind a Cloud bridge.

The real rewrite (`W/server.ts:65–73,1656–1687`, `W/mcp-over-acp.ts:242–285`, `W/mcp-shim.ts:11–29`) emits untyped stdio, Bun's executable and the sibling shim path, with `NORI_ACP_MCP_SOCKET` and `NORI_ACP_MCP_SERVER_ID` carrying the socket and opaque route. The shim sends the route first, then pipes lines. The installer copies the scripts together (`bootstrap/install-base.sh:455–456,601`, `src/nori-vm-providers/modal/staging.ts:55`). The managed launcher (`bootstrap/scripts/agent-runtime/nori-managed-host.sh:34–43,133–137`) uses `nori host --stdio`. Disabling client MCP injection there concerns the extra Nori client server. The supplied stdio servers survive, verified by the controls and by nori-cli `d322d8a59a6d57e4bd66580f215e60001f5820e1` under `nori-rs/harness/src/managed_acp.rs:228–253` and `backend/managed_additions.rs:83–109`.

**Repair before merge.** Gate known unsupported cases. Where worker selection happens after initialize, reject setup explicitly or return a visible actionable incompatibility before a tool-dependent turn. Test the actual sandbox where supported. The srt launch in `src/nori-vm-providers/srt/provider.ts:594,952–965` needs particular attention. Sandbox runtime 0.0.76 can block AF_UNIX with apply-seccomp on Linux (`dist/sandbox/linux-sandbox-utils.js:1453–1465`). Socket reachability is unverified there. Keep the sandbox policy intact.

### 3. Blocking attachment cleanup and stale routing

**Observed** in [strict.txt](strict.txt) using normal SDK setup and a simulated harness.

* Two devices attached to the same account. The declaring device closed with `_meta["nori/releaseWhenUnattached"]` while the other remained. Its socket stayed open. It received no disconnect and still received `tools/list` during the other device's prompt. `P/agent.ts:876–889` and `P/registry.ts:1905–1931` detach the session and defer release. The hub handles a socket departure or full destruction (`P/agent.ts:342–350`, `P/registry.ts:2074–2085`, `P/mcp-over-acp.ts:312–345`), leaving this narrower departure unhandled.
* One client resumed with a new server ID and the same name. The worker received two entries named `synthetic-tools`. `P/mcp-over-acp.ts:235–275` clears a holder and still enumerates every route. Codex rejects duplicate normalized names (`dist/index.js:36858–36865`). Claude keys by name and can overwrite an entry.

**Additional source risks.** On withdrawal or same-principal replacement, old links and pending requests lack matching revocation. Reverse routing checks the cached attachment and connection ID without checking current ownership or membership (`P/mcp-over-acp.ts:349–366`). An asynchronous open can finish after holder change (`:503–560`). Waiters are keyed by attachment (`:565–592`). Rebinding can filter participants (`P/registry.ts:1492–1525`) without equivalent hub cleanup.

**Repair before merge.** Revoke by session and attachment on close, loss of access, withdrawal and replacement. Invalidate outstanding opens, cancel affected calls, disconnect old client links, and recheck the live holder in both directions across awaits. Preserve a disconnected declaration for genuine reconnect separately from an explicit withdrawal. Install unique active names. Test partial close alongside full release, concurrent handoffs and another unaffected session on the same socket.

### Policy decision for authenticated shared conversations

The production entry checks human bearer identity, org and holds (`src/inbound-events/acp/acp.ts:20–60`). The transport assigns a client identity (`src/nori-acp-middleman/transport/index.ts:79–126`). Chat permissions are checked separately (`src/access-rules/chats.ts:78–109`, `P/registry.ts:1191–1196,1256–1278`). The loopback endpoint refused a missing bearer. The pinned suite confirmed unknown cross-conversation routes are refused and another principal cannot take over an existing ID. I found no evidence of unauthenticated access. Production identity verification was outside the exercise.

**Who authorizes use of personal tools?** In the synthetic shared conversation, a second principal explicitly permitted to prompt as an admin declared the same T3 built-in ID. Setup succeeded. During the second principal's turn the first device saw `mcp/connect` and `tools/list`, and the second saw neither. This exercise stopped at discovery. The hub uses the conversation and first declaring principal for that ID, counts the collision, and does not select tools by turn author (`P/mcp-over-acp.ts:235–275,410–463`). The main session's automatic permission selection (`T/acp/client.ts:1107–1136`) supplies no separate consent from that device.

Decide before enabling shared use whether permission to prompt also grants permission to invoke another participant's local tools. I recommend limiting tools to the declaring attachment's turns by default, explicit opt-in to broader sharing, and a visible collision response. If conversation-wide tools are intentional, document the audience and revocation controls. A session close still needs to revoke that attachment under either policy.

### 4. Reconnect, restore and attribution

**Observed.** The pinned tests confirmed prompt failure of an in-flight callback on client departure (`-32000`), rebind via load, replay of the MCP handshake on the next request, no repeated call, and disconnect on full conversation close. In the independent test, after resume the first worker notification `notifications/roots/list_changed` vanished. The subsequent list request triggered connect, initialize, initialized and discovery. `P/mcp-over-acp.ts:441–463,477–501,503–560` reopens only for a request. Rebind before the first post-reattach notification and preserve ordering. Never queue or retry a tool invocation of uncertain outcome.

In the wire test the original declared ID came back on connect, all sampled client-bound callbacks carried the conversation ID, and a request's `toolCallId` survived. A supplied notification ID did not (`:454–462,492–500`). `W/mcp-over-acp.ts:104–115,317–328` passes inner params but has no automatic mapping to ACP tool events. Preserve supplied optional attribution where applicable, keep inner IDs and top-level routing distinct and avoid inventing attribution.

**Source-only recovery concerns requiring regression coverage.**

1. In the worker transport, sequence acceptance precedes completion of an asynchronous callback. A dropped stream while the client answers can leave both success and fallback error sends targeting a disconnected stream. The detached handler can reject, the replayed request may be deduplicated, and the shim's pending map has no deadline (`T/acp/client.ts:987–1003,1022–1026,1050–1076,1250–1259,1341–1345`, `T/reliable-link.ts:186–193`, `W/mcp-over-acp.ts:86–91,295–300`). Bound the wait, settle once, and recover only an already-computed response where safe.
2. Adoption after broker restart builds a fresh client without the prior MCP route/link maps or initialized resume/load flags (`S/acquire.ts:992–1048`, `S/adopt.ts:43–46,77–88`, `T/acp/client.ts:283–284,377–393`, `P/mcp-over-acp.ts:211–217,247,398–405,430`). A surviving shim can refer to an unknown link and the next prompt can miss reinstallation. Require a safe remap or fresh handshake after the adopted turn, with explicit failure for orphaned calls. A same-process resume test cannot establish this behavior.
3. Terminal close, explicit restart and disconnect TTL clear the active child. Its eventual close handler returns early on identity mismatch before the only tunnel reset (`W/server.ts:1132–1134,1161–1163,1215–1219,1509–1518`). Reset the outgoing child's tunnel when relinquishing it, and verify all pending traffic settles without touching a successor.

### 5. Data hygiene and touched documentation

* `P/mcp-over-acp.ts:61–135` validates raw entries before the SDK can discard them. The loopback runs accepted the declaration on new, load and resume and rejected all nine mixed combinations of those operations with stdio, HTTP and SSE. Each returned `-32602`. Rejection canaries from env and headers were absent from responses and captured broker output.
* `T/acp/client.ts:1084–1085,1149–1155` separates callbacks from session updates. `W/server.ts:1656–1660` consumes tunnel replies before ordinary logging. In the independent storage and load test, the callback-only canary stayed out of both, while normal tool input and result appeared in both. Real Claude also emitted the synthetic answer via a tool update. See `src/core-services/stateful/resume/transcript-recorder.ts:1329–1339,1398–1413` and `src/nori-acp-middleman/conversations.ts:719–732`. Establish and document the retention policy for tool updates and shared history.
* Ordinary setup and ACP updates are subject to wire logging (`W/server.ts:1179–1184,1681–1687`). Rewritten setup includes the server name, shim details and opaque route. For methodless reverse replies, redaction depends on the last 1,024 remembered IDs (`W/mcp-over-acp.ts:33,73–83,131–137,335–359`). A buffered or replayed reply logged after eviction could lose redaction (`W/server.ts:1075–1083,1293–1303`). This is a source risk, with no observed secret exposure. Carry sensitivity or a redacted representation with each buffered frame and test delayed flush and replay.
* Correct the unconditional installation language in `src/nori-acp-middleman/docs.md:63`, plus installation, first-message rebind, attribution, revocation and logging claims in `P/docs.md:139–142,184–186` and `W/docs.md:43–45,53–55`. The old-worker caveat is accurate. Qualify legacy Cloud by release. `src/nori-acp-middleman/transport/docs.md:19` describes the 1 MiB cap. `T/docs.md:28–29` and `T/acp/docs.md:24` describe bridge signaling and routing. These mechanisms do not prove first-turn tool availability.

## Handroll #37

**Approve within scope.** Only `crates/nori-acp-router/tests/remote_connector.rs:1518–1650` and `crates/nori-acp-router/docs.md:8,42–43,72` changed. The published next build has the PR parent's runtime. The distinction between connectors is material.

| Linux x86_64 release | Source | Observed on loopback |
|---|---|---|
| `handroll-v0.86.1` | `743ee53b9eeba2b4acd3b529e3ab09ebf5c6e750` | Cloud went to `/api/sessions/acp-capabilities` even with the opt-in variable. No ACP MCP capability. Explicit remote passed duplex frames against a bare WebSocket. |
| `handroll-v0.86.1-next.1` | `7c6a771ec63d80f6f67da4fcccf55529d07be09d` | With `NORI_CLOUD_TRANSPORT=acp`, authenticated Cloud passed real stdio to the pinned local `/acp`. Against a scripted peer it also correlated out-of-order replies, cancelled a pending request on drop, initialized again and resumed with the original declaration without redelivering the call. |

See [transport.jsonl](transport.jsonl) and the `handroll:true` case in [broker.jsonl](broker.jsonl). Under `crates/nori-acp-router/` compare stable `src/lib.rs:194–217`, `src/backend/cloud.rs:54–85` with the PR's `src/lib.rs:207–226`, `src/remote/cloud.rs:44–94,190–207`, `src/remote/cloud/recovery.rs:44–85,150–204,224–250,279–293`. An unset variable still selects the legacy facade. If initial capabilities were generated locally before authentication, restart the connector after login for a fresh handshake. The broker rejects duplicate initialize on one connection (`src/nori-acp-middleman/transport/connection.ts:135–139`).

Sessions `bootstrap/handroll.lock.json:4–8` pins stable on the worker. Identify the actual **client** release and opt-in for acceptance. A successful explicit remote test proves neither Cloud authentication nor recovery. No Handroll runtime fix is required for the tested next path. Do not advertise general stable Cloud support from this PR.

## Reproducing the evidence

Linux x86_64, Bun 1.4.2. Use a disposable, short absolute scratch path for Unix sockets. No live endpoints or credentials are needed. Use the pinned Sessions checkout, its frozen broker dependencies, the two extracted release executables from tilework-tech/nori-handroll and the preprovisioned worker CLI runtime. Verify the archive SHA-256 values before running.

| Archive | SHA-256 |
|---|---|
| `nori-handroll-0.86.1-linux-x86_64.tar.gz` | `e4b2387dc8b8a6c3a39fd3345557fb9c6b697e8762cfbc91ae56b91e38566e72` |
| `nori-handroll-0.86.1-next.1-linux-x86_64.tar.gz` | `69f6a54ad085a30e9d4045e4ba76092cde1067e6025193c70d0615d0ef09abf3` |

The adapter packages match `bootstrap/base.lock.json:26–42` by tarball digest. The CLI runtime contained codex-acp 2.14.1 with Codex 0.177.3, claude-agent-acp 0.102.0 with Claude Code 2.1.321, and Nori 0.30.0-next.3. The adapter probe uses temporary homes, local OpenAI/Anthropic response fixtures, equivalent Claude defaults from `S/config-builder.ts:202–244` with additional Bash, Write and Edit denials, the actual tunnel rewrite, Unix socket and spawned Bun shim. Managed runs copy the pinned launcher into each temporary home. Keep the working folder disposable.

```bash
# Set P to this proof directory, B to Sessions broker/server and D to scratch.
# All three must be absolute. Place the extracted binaries as shown below.
mkdir -p "$D/home"
cd "$B"
bun install --frozen-lockfile --ignore-scripts --network-concurrency 4
env -i PATH="$PATH" HOME="$D/home" NORI_ORG=local bun test --max-concurrency 1 \
  ./test/features/acp-middleman/mcp-over-acp.test.ts \
  ./test/fleet/acp-bridge-mcp-over-acp.test.ts
cd "$D"
bun "$P/handroll.ts" ./nori-handroll next/nori-handroll
bash "$P/run-cases.sh" "$B"
PEER="$D/next/nori-handroll" bash "$P/run-cases.sh" "$B"
for mode in no-reopen old native; do bash "$P/run-cases.sh" "$B" "$mode"; done
for agent in codex claude; do
  ADAPTER="$agent" bun "$P/adapter.ts" "$B" "$HOME/.nori/npm/cli-runtime" "$(command -v nori)"
done
# Expected to fail on the pin. Run separately to assert the desired behavior.
STRICT=1 bash "$P/run-cases.sh" "$B"
STRICT=1 ADAPTER=codex bun "$P/adapter.ts" "$B" "$HOME/.nori/npm/cli-runtime" "$(command -v nori)"
```

* [pinned-tests.txt](pinned-tests.txt) records 25 passing tests and 153 assertions. This includes a bridge test with a fake harness and real shim.
* [run-cases.sh](run-cases.sh) copies the pinned test's fixture prefix into scratch and appends [review-cases.ts](review-cases.ts). The first case uses the local remote transport with a synthetic authentication callback, directly or through Handroll. The remaining cases use SDK attachments, the middleman, local transcript storage and simulated worker acquisition. The three unsupported variants change only fixture conditions. Diagnostic mode records behavior. Strict mode asserts the expected notification, attachment and rotation outcomes. [strict.txt](strict.txt) records three passes and three failures with scratch paths normalized.
* [handroll.ts](handroll.ts) tests release executables independently. [adapter.ts](adapter.ts) records both setup orders on both hosts. The first prompt follows setup by 20 ms. Claude assertions require exactly one call and an answer at the provider. [Codex strict mode](codex-strict.txt) additionally requires echo exposure after late configuration and failed for both hosts.
* Coverage stops short of running the unmodified T3 application, real authentication, a whole live Cloud turn, a full HTTP streaming matrix, a hot broker replacement, worker transport loss mid-callback, sandbox-specific execution and production logging. Before live acceptance, repeat first-prompt discovery and a single inert call through the entire chain, exercise cold restore and adoption, then check partial close, release and replay using distinct permitted identities. Do not retry an ambiguous invocation.
