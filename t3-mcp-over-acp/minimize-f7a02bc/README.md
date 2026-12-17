# MCP declarations: credentials stay local, nothing-to-forward is refused

This follows up independent review `f4ef8351` ([../independent-opt-in-27cd3063](../independent-opt-in-27cd3063)). Every value here is synthetic.

| Patch | Head | Parent (unchanged) |
|---|---|---|
| Handroll #39 | `f7a02bc` | #38 `6784e34` |
| Sessions #3721 | `a18819fb` | #3720 `27cd3063` |
| Registry #323 | `fe62b65` | #322 `c5946af` |

```mermaid
flowchart LR
  T[T3 Code: t3-code acp + local command + remote URL] --> H[Handroll nori cloud]
  H -->|type/name/serverId of acp, type of others| B[broker]
  H -. env, headers, command, args, URL .-x B
  B -->|forwarding off| OFF[ignore all, chat works]
  B -->|on, has an acp entry| ON[forward acp, skip others]
  B -->|on, no acp entry| REF[-32602: nothing can be forwarded]
```

## Outbound minimization ([outbound.ts](outbound.ts), [result](outbound-result.jsonl))

The Handroll binary is started the way T3 Code starts it (`acp --type cloud`) against a scripted loopback broker. The client sends `session/new`, `session/load` and `session/resume` with marked env, header, command, argument and URL values. The socket is then dropped so recovery resends the three resumes.

| `NORI_CLOUD_FORWARD_MCP` | Setups checked | Markers at broker | `mcpServers` at broker |
|---|---|---|---|
| unset | 6 | 0 | `acp{name,serverId}`, `stdio`, `http` |
| `0` | 6 | 0 | same |
| `1` | 6 | 0 | same |

At `6784e34` the review measured these markers at the receiver on both setup and resume. The new `cloud_acp_sends_only_the_safe_fields_of_mcp_declarations` test failed there ([red](red-handroll-6784e34.txt), sentinel text stripped) and passes now.

## Refusal when nothing can be forwarded

Forwarding is on, and the list holds only stdio, HTTP, SSE or unknown entries, or the reduced transports Handroll now sends. `session/new`, `session/load` and `session/resume` all answer `-32602`:

> None of the N MCP servers declared can be forwarded. Nori Cloud runs only servers the client serves over this connection, declared with type "acp". Declare one, or turn forwarding off (unset NORI_CLOUD_FORWARD_MCP).

Nothing is allocated or attached, and the client sees 0 MCP frames. 21 tests failed at `27cd3063` ([red](red-broker-27cd3063.txt)) and pass now. With forwarding off, the same lists still chat normally.

**Mixed lists (current behavior, Cliff's decision).** An `acp` entry beside others is accepted: the `acp` server is forwarded and the others are skipped. That rule sits in one function, `refuseNothingForwardable`, and the parser's skip.

## Reviewer kit through Handroll's public entry point ([output](reviewer-kit-router.txt))

The review's `run.sh` was run with the broker at `a18819fb` and this Handroll build.
- All four supplier-choice cases pass: unset, `0` and client-key-off chat with 0 installs and 0 calls. `1` installs one tool, calls it once, then goes offline (`-32000`, 0 callbacks) after a restart with `0`. Client-key-on works with the env set to `0`.
- The three "unsupported transport offered alone" cases now fail at their first `session/new`, which is refused with the message above. Those cases asserted the old accept-and-skip behavior.

## Suites

- Broker: `mcp-over-acp.test.ts` passes 89 of 89; the full suite passes 42,312 with 0 failures and 153 skipped; `tsc` and boundaries are clean. The privacy test still finds no marker in logs, stored transcripts or replay.
- Handroll: all `nori-acp-router` tests pass and clippy reports no warnings.
- GitHub CI does not run on these stacked PRs; their workflows trigger only for PRs into `main`.

## Limits

- A direct client that is not Handroll still sends its full entries to the broker. The broker skips or refuses them unread.
- Handroll's answer before sign-in predicts the grant from the env; a Native managed host can still decline.
- No live T3 UI, hosted auth, release or Dev run.
