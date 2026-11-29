# #822 independent verification: head a8a30649 vs main 0f03b2ff

- PR head: `a8a3064949c18d5d09ce77e8c5bdf5f5691a367d` (`fix/exit-card-wordmark-tool-counts`)
- Control: `0f03b2ff8819f84b2044fb22e1f5a75344050a44` (`main`, the merge base)
- Both built from source as `nori` dev binaries, each with its own `CARGO_TARGET_DIR`. Linux (Modal), tmux 3.3 panes as real PTYs.
- All data is synthetic. The agent is my own ACP fixture (`scripts/verify_agent.py`), written separately from the implementer's.

## Verdict: fix one regression before merge

Everything requested works: the `〉nori CLI` heading, `6 fetch / 4 Parallel Web Search / 1 execute`, and subagent types listed once each in a stable order. Nested false metadata stays out. One regression against main remains, and it has a minimal synthetic case (R1). The other findings are limitations that main shares or handles worse.

### R1: distinct generic tools merge when an argument repeats the last word of the tool name (regression)

`Weather Report {"format":"Report"}` ×2 and `Weather Alert {"level":"Alert"}` ×1:

| main | PR |
|---|---|
| `2 Weather Report`, `1 Weather Alert` | `3 Weather` |

![main overcut](images/base-overcut-120.gif)
![PR overcut](images/head-overcut-120.gif)

The tail rule in `generic_tool_name::cut` accepts a plain space as the boundary. A one-word argument that ends the title therefore cuts the tool's own name. The unit repro is `overcut-repro.patch`, which adds one test to `tui/src/chatwidget/tests/exit_stats.rs`. On a8a30649 it fails with `{"Weather": 2}`. The other 2013 `nori-tui` lib tests pass.

Suggested fix: accept a whitespace-only boundary only when the matched argument has more than one word. A punctuation boundary (`:`, quotes, brackets) works as now. This keeps `Parallel Web Search bare form` (V3) and fixes R1. A one-word query after a bare space then falls back to the title the call had before it finished, which is the PR's existing fallback.

## Scenarios (plain `nori`, 120 columns unless noted)

| # | Scenario | main | PR | Result |
|---|---|---|---|---|
| C1 | Core: 4 OpenCode-shaped searches (`websearch` → input → `Parallel Web Search: q`), 6 fetch, 1 execute, 5 delegations (scout/drafter), and 1 tool with nested `agent_type` plus `agentType` in an array | 4 per-query rows; subagents `scout · drafter · nested-false` | `6 fetch  4 Parallel Web Search  1 ticket_lookup / 5 think  1 execute`; `scout · drafter` | ✅ fixed |
| C1w | Core at 80, 40 and 20 columns | per-query rows wrap at 40 and 20 | one row each; at 20 columns the heading wraps as `〉nori CLI` / `session ended` | ✅ |
| P1 | Repeated and partial updates: completion sent 3 times (completed, then failed); renamed after completion; title and input in separate updates with a bare completion; completed at the first event, then a stray in_progress; failed call; one never-finished call | 4 per-query rows | `4 Parallel Web Search` (the unfinished call is not counted) | ✅ |
| U1 | Unknown tools: `frobnicate`, an empty title, a title that is only argument text, `Mystery Tool: abc`/`def` with no string input, `Tool: synthetic-mcp/lookup` (codex-acp MCP shape) | 6 rows | `2 Other`, the two Mystery rows, MCP title kept, `frobnicate` | ✅ as documented |
| X1 | Common prefixes: `Alpha Lookup:`/`Beta Lookup:`, `Web Search:`/`Web Search Pro:`, `Search:`/`Search Docs:` ×2 | 7 rows with queries | `2 Search Docs`, and `Alpha Lookup`, `Beta Lookup`, `Web Search`, `Web Search Pro`, `Search` once each | ✅ |
| X2 | Enum argument repeats the last word of the name | separate | merged | ❌ R1 |
| V1 | Title formats: `"q"`, `“q”`, `(q)`, `[q]`, bare space, a query containing `Search web for search`, padded whitespace | one row per call | `7 Parallel Web Search` | ✅ |
| V2 | Title text differs from the input: case changed, or truncated with `…` | own rows | `2 websearch` (the title before the call finished) | ⚠️ L1 |
| L | Replay-shaped: completed `tool_call` with output and no `rawInput` | 3 per-query rows | 3 per-query rows | ⚠️ L2, unchanged |
| L0 | Completed `tool_call` with no input, content or locations | not shown, not counted | same | ⚠️ L3, unchanged |
| S1 | Subagent shapes: MCP-wrapped `arguments.subagent_type`, batch `tasks[].subagent_type`, a JSON-string input, a blank type, `" padded-top "`, `agentType`, nested false `filter.agent_type`, a repeated `scout`, a numeric type | `wrapped-mcp · wrapped-batch · " padded-top" · camel-top · nested-false · scout` | `padded-top · camel-top · scout` | ✅ intended (see S1 below) |

![main core](images/base-core-120.gif)
![PR core](images/head-core-120.gif)
![PR core 40](images/head-core-40.gif)
![PR variants](images/head-variants-120.gif)
![PR subagent shapes](images/head-wrapped-120.gif)

## `nori attach`

`nori attach` prints no goodbye card on either revision. A joined client ends no session (`app/event_handling.rs`, `if self.joined.is_some()`). This is existing behavior, not part of #822. In attach mode I read the same `SessionStats` through `/context` ("Subagents observed"), at 120 and 40 columns:

| Case | main | PR |
|---|---|---|
| live: attach, then prompt from the client (core) | scout, drafter, nested-false | scout, drafter |
| replay: `host new --prompt`, then attach after the turn finishes (core) | scout, drafter, nested-false | scout, drafter |
| live and replay with subagent shapes | wrapped-mcp, wrapped-batch, " padded-top", … | padded-top, camel-top, scout |

Tool counts have no attach surface, so plain `nori` and the PR's unit tests cover them. Both paths feed the same `ChatWidget::handle_session_event`.

## S1: top-level-only subagent extraction

- The PR no longer counts types nested under other keys, such as codex-acp's MCP `{"server","tool","arguments":{"subagent_type":…}}` or batch arrays. None of the supported adapters delegates in that shape:
  - claude-agent-acp reads `subagent_type` from the top level of `rawInput` (`subagentIdentity` in `src/native-subagents.ts`).
  - OpenCode's task input is top level.
  - codex-acp drops `CollabAgentSpawn*` events, so Codex subagents come only from transcript enrichment, which this PR leaves unchanged.
- A JSON-string-encoded input was not counted on either revision.
- New on the PR: types are trimmed, and blank or non-string types are ignored.

The nested shapes are a deliberate trade-off, not a regression of supported behavior. Nested false metadata (`filter.agent_type`, `rows[].agentType`) stays out in plain mode, live attach and replay attach.

## Limitations (not regressions)

- **L1:** when the final title doesn't contain the argument text verbatim (different case, or truncated with `…`), the call counts under the title it had before it finished. For OpenCode that is the tool ID `websearch`, so one tool can show as two rows (`7 Parallel Web Search` + `2 websearch`). Main showed 9 rows.
- **L2:** a replay without input has no argument text to cut at, so each query keeps its own row, as on main.
- **L3:** calls without input, content or locations are dropped before stats by `presentation::is_generic_tool_call`. This is existing behavior.
- **L4:** generic tools with no string input keep their whole title (`Mystery Tool: abc`/`def`), as on main. Structured names need the ACP schema upgrade the PR describes.

## Checks

- `cargo test -p nori-tui --lib` on a8a30649: 2013 passed, 2 ignored. The first run had 10 failures only because `mock_acp_agent` wasn't built yet; after building it they all pass. With `overcut-repro.patch` applied, its one test fails as described in R1.
- PR CI at a8a30649: Linux checks, Linux lint, macOS checks, macOS lint and cargo-deny all pass.
- Reproduce: build both revisions, then run `bash scripts/matrix.sh.txt`. Pane text for every case is in `captures/`.

```mermaid
flowchart LR
  A["synthetic ACP agent<br/>(9 scenarios)"] --> P["plain nori<br/>main vs PR"]
  A --> T["nori host + attach<br/>live / replay"]
  P --> C["goodbye card<br/>120 / 80 / 40 / 20 cols"]
  T --> X["/context subagents"]
  C & X --> V["verdict: fix R1,<br/>rest verified"]
```
