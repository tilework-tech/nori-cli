# Independent review of skipped tool servers

**Pass for Cliff’s supplier-facing requirement in the local T3 thread. Gap in the stronger once-per-conversation claim.** Stock T3 displayed an informational row, saved it with the turn and kept using the supported server. An ordinary socket reconnect was quiet. After a clean T3 server exit, the next prompt in the same thread produced a duplicate. Nori’s stored transcript and downstream replay contained no notice. Anyone expecting to find it there will not see it.

| Scoped review | Base | Head | GitHub at review |
|---|---|---|---|
| [Sessions #3722](https://github.com/tilework-tech/nori-sessions/pull/3722) | `a18819fbcd58b9dbcf11608ff1cb798a25e0e98f` | `b1c893000c34a73c65bbc9f57b04bf61f411bcc7` | [No reported checks or Actions runs](ci-3722.json). CI unverified. The [branch filter](https://github.com/tilework-tech/nori-sessions/blob/b1c893000c34a73c65bbc9f57b04bf61f411bcc7/.github/workflows/ci.yml#L1-L7) excludes this stacked base. |
| [Registry #324](https://github.com/tilework-tech/nori-monorepo/pull/324) | `fe62b65bf2343a667b44d4c935350f13906560f5` | `2bfecda46f5e9dc2e9c0d793062016e0d63aa5a1` | [Monorepo Sanity, 1/1 successful](ci-324.json) |

Checked the PR rollups, head check runs and Actions runs. The separate legacy combined status endpoint for Sessions returned 403. Both scoped diffs passed `git diff --check`.

## What appeared

These are screenshots of the **actual T3 Code v0.1.16 web client** connected to its stock local server. The [previous render kit](../skipped-notice-b1c89300/README.md) illustrates frames. It cannot establish client display or retention.

![Expanded first-turn row and a quiet second turn after automatic recovery](expanded.png)

With forwarding enabled, one inert local command named `notes` alongside T3’s own `t3-code` produced the following expandable row before the first assistant reply.

> **1 tool server skipped**
>
> Nori Cloud can only use tool servers your app shares over this connection, so it left out 1 local command server. Your shared tool servers still work in this conversation.

- The [T3 projection](after-reconnect.json) records a completed `system_notice`, level `info`, at 20:27:39.755 UTC between the user message and the assistant response. The collapsed line can truncate before the reason. Clicking it exposes the full wording. [T3 thread show](show.json) only returned user and assistant messages.
- [Handroll](https://github.com/tilework-tech/nori-handroll/blob/f7a02bc2bbb70a7778065de382b7d1aff964309c/crates/nori-acp-router/src/remote/cloud.rs#L480-L520) sends only the unsupported transport kind. The [observed new and resume requests](broker.jsonl) had `t3-code` and `{"type":"stdio"}`. Counts by kind satisfy the request for a plain-English explanation when names are unavailable. They cannot identify which of several commands was skipped. A replacement with identical counts is indistinguishable. Keep the field minimization.
- The synthetic upstream requested MCP initialization, listed five actual T3 tools and called `tool_search` with “project”. T3 returned project tool definitions including `t3_project_list` on all four opted-in turns, including after reconnect. The tool result, not the scripted “synthetic reply”, demonstrates usability. See [broker observations](broker.jsonl) and [turn outcomes](t3.jsonl).
- With a plain HTTP server named `search` added, [T3 filtered it before sending](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/packages/provider-acp/src/server/AcpSessionRuntime.ts#L2411-L2429). [Two rows appeared](with-http.json). T3’s [own warning](https://github.com/pingdotgg/t3code/blob/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff/packages/provider-acp/src/server/adapter.ts#L7040-L7076) names search and says local commands still work. That generic sentence conflicts with Nori’s more specific info row explaining that one command was skipped. The broker never received search. An SDK offer containing both unsupported transports can produce a two-server count. Do not promise that exact output for stock T3.

![T3’s own HTTP warning and the broker info row, both expanded](http-both.png)

## Persistence and repeat delivery

| Operation | Observed outcome |
|---|---|
| Fresh downstream `session/load` with forwarding off, after each turn | The scripted reply was present both on disk and in replay. Neither included the title or explanation. A new Nori reader cannot reconstruct this supplier-only row. |
| Terminate the idle WebSocket after turn one | Handroll reinitialized and automatically issued one `session/resume` with the same minimized list. Turn two completed with the tool working and no duplicate. |
| Browser reload, then cleanly stop and restart T3 with the same data directory, keeping the broker alive | [One row on reopening](restart.png). The selected T3 SQLite fields were identical to [the pre-restart projection](after-reconnect.json). This is saved T3 history, independent of Nori replay. |
| Send another prompt after restart | T3 had sent `session/close`. It loaded the same broker transcript with the same list. A second info row appeared on turn three, with the first still visible. [Projection](after-restart-turn.json) and [screenshot](third.png). |
| Two SDK attachments of the same principal both offer the list before either prompts | Each received a notice on its own turn. This separate edge was reproduced only with the SDK. |

**Smallest correction.** Qualify [#324](https://github.com/tilework-tech/nori-monorepo/blob/2bfecda46f5e9dc2e9c0d793062016e0d63aa5a1/docs/acp-extensions.md#L375-L390) to say “Nori excludes the notice from stored history and replay. The supplying app may save it. Automatic reconnect to the same live session suppresses repeats. Closing and reopening can show it again on the next prompt.” Remove the stale “open decision” in [the parser comment](https://github.com/tilework-tech/nori-sessions/blob/b1c893000c34a73c65bbc9f57b04bf61f411bcc7/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L181-L186).

If the promised once-per-person behavior must span a clean close, retain a bounded record of the last delivered set per principal and transcript independently of live route teardown and recheck it at delivery. Keep skipped details out of the shared log. [Close](https://github.com/tilework-tech/nori-sessions/blob/b1c893000c34a73c65bbc9f57b04bf61f411bcc7/broker/server/src/nori-acp-middleman/proxy/registry.ts#L2082-L2098) calls [forget](https://github.com/tilework-tech/nori-sessions/blob/b1c893000c34a73c65bbc9f57b04bf61f411bcc7/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L670-L681), clearing the in-memory record. [The check runs at offer time](https://github.com/tilework-tech/nori-sessions/blob/b1c893000c34a73c65bbc9f57b04bf61f411bcc7/broker/server/src/nori-acp-middleman/proxy/skipped-mcp-notice.ts#L121-L170), so two pending attachments can both deliver. Broker restart can also reset this state by inspection. No broker restart was tested.

## Controls and scope

- [Stock broker and bridge tests](stock.txt) passed 125/125 including [14 notice cases](https://github.com/tilework-tech/nori-sessions/blob/b1c893000c34a73c65bbc9f57b04bf61f411bcc7/broker/server/test/features/acp-middleman/mcp-over-acp.test.ts#L2243-L2574). These use synthetic SDK clients. No notice on setup or someone else’s turn. The supplier receives it on its next own prompt. Other participants do not receive it. Safe labels can be shown directly, other names are counted, and a CLI or external client without notice support receives text. They cover reordered lists, changed sets, reconnect before first prompt, ordinary load/resume, refusals and privacy. Their reconnect closes the connection without first sending ACP `session/close`.
- [Three supplemental SDK checks](lifecycle.txt) asserted no duplicate. The drop passed. Explicit close and overlapping attachments failed. [Reproduction](REPRODUCE.md).
- [Default off with stock T3](off.png) delivered two minimized stdio declarations, no installed route, [no skipped-server notice](off.json) and a completed conversation turn. [Six additional transport controls](controls.txt) passed with the same full Handroll binary and synthetic clients. Opted-in unsupported-only lists were refused with `-32602` for new/load/resume (5 lists × 3 methods), no acquisition or tool callback. Off, all 15 were accepted and ignored. Empty lists succeeded. The opted-in shared case reports no notice because another participant prompted. Unsupported-only is a protocol control, since T3 in the opted-in case supplied its own supported server.
- Local loopback only. The stock T3 distribution and unmodified full Handroll #39 debug build used normal commands. The Sessions PR’s real WebSocket transport, middleman and local transcript store ran inside the repository test fixture, with synthetic authentication, machine acquisition and scripted harness. No hosted broker, deployed connector, real model, or production service was tested. This establishes local behavior, not hosted acceptance.
