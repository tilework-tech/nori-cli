# #822 retest: head 7098eb1f vs previous head a8a30649 vs main 0f03b2ff

- PR head: `7098eb1fe5ce253c91a75300426cdf76437efa20` (`fix(tui): keep one-word arguments from cutting tool names`)
- Previous head (failing control for R1): `a8a3064949c18d5d09ce77e8c5bdf5f5691a367d`
- Main: `0f03b2ff8819f84b2044fb22e1f5a75344050a44` (merge base, unchanged since the first verification)
- Each revision is a `nori` dev binary built from source in its own `CARGO_TARGET_DIR`. Real PTYs in isolated tmux panes on Linux (Modal).
- All data is synthetic. This run uses the same ACP fixture as `../verify-a8a30649/` (`scripts/verify_agent.py`), with new scenarios added: `mixed`, `oneword`, `bare` and `residual`.

## Verdict: R1 fixed, no new regression in the requested cases. Ready for Cliff's review.

One narrower case of the same kind remains (N1). It needs an unpunctuated multi-word argument equal to the end of the tool name. The previous head shares it. I consider it non-blocking. It has a minimal unit repro.

## R1 retest

| Scenario | main | a8a30649 | 7098eb1f |
|---|---|---|---|
| `overcut`: `Weather Report {"format":"Report"}` ×2, `Weather Alert {"level":"Alert"}` ×1 | `2 Weather Report` · `1 Weather Alert` | `3 Weather` ❌ | `2 Weather Report` · `1 Weather Alert` ✅ |
| `mixed`: Cliff's core example (4 OpenCode-shaped searches, 6 fetch, 1 execute, 5 delegations, nested false `agent_type`) + overcut + one-word punctuation forms + bare multi-word titles | 18 rows, one per query; subagents `scout · drafter · nested-false` | `7 Parallel Web Search · 6 fetch · 5 Lookup · 5 think · 3 Weather · 1 execute · 1 ticket_lookup`; `scout · drafter` | `7 Parallel Web Search · 6 fetch · 5 Lookup · 5 think · 2 Weather Report · 1 Weather Alert · 1 execute · 1 ticket_lookup`; `scout · drafter` ✅ |
| `oneword`: `Lookup: alpha`, `Lookup "beta"`, `Lookup (gamma)`, `Lookup [delta]`, `Lookup = epsilon` | 5 rows | `5 Lookup` | `5 Lookup` ✅ |
| `bare`: `Parallel Web Search <q>` with 3 multi-word queries | 3 rows | `3 Parallel Web Search` | `3 Parallel Web Search` ✅ |
| `mixed` at 80, 40, 20 columns | per-query rows wrap | grouped | grouped. At 20 columns the heading wraps as `〉nori CLI` / `session ended` ✅ |

![main mixed](images/base-mixed-120.gif)
![a8a30649 mixed](images/head-mixed-120.gif)
![7098eb1f mixed](images/new-mixed-120.gif)
![7098eb1f mixed 40](images/new-mixed-40.gif)
![7098eb1f mixed 20](images/new-mixed-20.gif)

## Regression check against a8a30649

The first verification's plain scenarios (`core`, `repeated`, `unknown`, `prefixes`, `variants`, `replay`, `replayout`, `wrapped`) were rerun on 7098eb1f. Each card's Messages, Tools and Subagents rows are identical to a8a30649's. That covers repeated and partial updates, unknown tools, common prefixes, quote/curly/paren/bracket/bare/padded title forms, replay without input, and the subagent shapes.

## `nori attach`

As before, `nori attach` prints no goodbye card (existing behavior on all three revisions), so subagents were read through `/context`.

| Case | main | a8a30649 | 7098eb1f |
|---|---|---|---|
| live `mixed`, 120 and 40 columns | scout, drafter, nested-false | scout, drafter | scout, drafter ✅ |
| replay `mixed` (`host new --prompt`, attach after the turn) | scout, drafter, nested-false | scout, drafter | scout, drafter ✅ |
| live and replay `wrapped` | — | padded-top, camel-top, scout | padded-top, camel-top, scout ✅ |

## Edge probes (`residual`)

| Probe | main | a8a30649 | 7098eb1f | Classification |
|---|---|---|---|---|
| `Site Web Search {"scope":"Web Search"}`, `Site Image Search {"scope":"Image Search"}` | separate | `2 Site` | `2 Site` | **N1**: regression vs main, unchanged vs a8a30649 |
| `Weather: Report {"format":"Report"}`, `Weather: Alert {"level":"Alert"}` | separate | `2 Weather` | `2 Weather` | Intended: punctuation always cuts (same as `Search: five`) |
| OpenCode-shaped `Docs Search rust` / `Docs Search tokio` (one-word query, bare title) | 2 rows | `2 Docs Search` | `2 websearch` | Changed vs a8a30649. A one-word bare query no longer cuts, so the call counts under the title it had before it finished (OpenCode's `websearch`). Still one row, better than main. Same fallback as L1 |
| `Weather Report daily {"format":"Report","period":"daily"}` | whole title | `Weather Report` | whole title | Same as main. Limitation |

![main residual](images/base-residual-120.gif)
![a8a30649 residual](images/head-residual-120.gif)
![7098eb1f residual](images/new-residual-120.gif)

### N1: a multi-word argument equal to the end of the tool name still cuts it

`multiword-residual-repro.patch` adds one test to `tui/src/chatwidget/tests/exit_stats.rs`. On 7098eb1f it fails with `{"Site": 2}`, where `Site Web Search: 1, Site Image Search: 1` is expected. It is the R1 mechanism with a two-word argument. A bare-space boundary still accepts any multi-word argument that runs to the end of the title, even when that argument is the tool's own name. It needs an enum-like multi-word value that repeats the name with no punctuation. None of the adapter shapes in this project send that, so I consider it non-blocking. A possible follow-up: refuse a bare-space tail cut that would leave a one-word name while the argument covers the rest of the title. Cliff should decide whether that's worth the extra rule.

## Tests and CI

- PR CI at 7098eb1f: cargo-deny, Linux checks, macOS checks, Linux lint and macOS lint all succeeded.
- `cargo test -p nori-tui exit_stats` at 7098eb1f: 11 passed. With the N1 repro added, that test fails as described and the other 11 pass.
- Full `nori-tui` suite at 7098eb1f: 2013 passed, 2 ignored, 1 failed. The failure was `markdown_stream::incremental_tests::streaming_cost_grows_linearly_with_message_length`, a wall-clock ratio check (8,000 lines took 643 ms vs 3× 200 ms). It passed 3 of 3 times run alone. The PR does not touch `markdown_stream`. Classified as a timing flake under full-suite load, not a PR regression.

## Files

- `scripts/`: fixture (`verify_agent.py`), `run_case.sh.txt`, `run_attach.sh.txt`, `matrix.sh.txt` (run with `bash`), `card_cast.py`
- `captures/`: text and ANSI pane captures, `v822-<base|head|new>-<mode>-<scenario>-<width>`. `head` = a8a30649, `new` = 7098eb1f
- `images/`: goodbye cards rendered from the ANSI captures with agg
- `multiword-residual-repro.patch`: N1 unit repro (not applied to the PR)
