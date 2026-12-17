# #854 independent retest: settle closed spans and hard breaks (`7cddb49`)

**Verdict: pass.** Head `7cddb49` (fix `ae85c51` plus test `7cddb49`). Parent `2b4a034` (#853). Previous reviewed head `b8a656f`.
Both findings from `../retest-b8a656f/` are fixed. Nothing new regressed in these probes.

All data is synthetic. Real `nori` ran in tmux against `mock_acp_agent`. The scripts are in `pr-852/stack5-independent/kit-retest3/`.

## 1. Short spans that cross the 8-line hold (`narrow/`)
Corpus: `md-hold.md`. Each cell is the number of answer rows that differ from the same build's one-chunk render, as text / with style.

| Width, chunk | Parent `2b4a034` | Previous `b8a656f` | Head `7cddb49` |
|---|---|---|---|
| 24, chunk 1 / 3 / 7 | 32 / 66 each | 10 / 44 each | **2 / 2 each** |
| 24, chunk 16 | 24 / 58 | 8 / 10 | **2 / 2** |
| 40, chunk 1 / 3 / 7 | 30 / 46 each | 11 / 27, 8 / 8, 11 / 27 | **2 / 2 each** |
| 40, chunk 16 | 22 / 38 | 8 / 8 | **2 / 2** |

- At the head, the only differing row in every run is probe 3's first line (`*an emphasis`). That span closes 9 lines after it opens, which is the PR's documented trade-off.
- Probe 5, at width 40: the row `closes on line four two lines later`, which the parent and `b8a656f` dropped, is back. The streamed rows keep their italic and code styles, with 0 literal `*` or backtick markers.
- All three builds produce identical one-chunk (final) renders.

| Width 40, 3-char chunks | Head streamed | Head final | Previous `b8a656f` streamed |
|---|---|---|---|
| | ![](narrow/hold-head-7cddb49-w40-c3/2-final-screen.png) | ![](narrow/hold-head-7cddb49-w40-c100000/2-final-screen.png) | ![](narrow/hold-prev-b8a656f-w40-c3/2-final-screen.png) |

## 2. Long runs of `\` hard breaks
**History advances mid-stream** (`hold/summary.txt`, 100×40, 16-char chunks every 1 ms): rows in history at 2 / 4 / 6 s.

| Answer | Parent | Previous `b8a656f` | Head |
|---|---|---|---|
| 3000 `\` lines (`G3000`) | 17 / 57 / 97 | **0 / 0 / 0** (10-row preview only) | 17 / 57 / 98 |
| 1000 `\` lines (`G1000`) | 18 / 58 / 968 | 0 / 0 / 968 | 18 / 57 / 968 |
| 1000 lines, unclosed `*` (`B1000`) | 16 / 57 / 967 | 16 / 56 / 967 | 17 / 57 / 967 |

The head draws settled hard-break rows without the backslash, as the final render does: at 6 s into `G3000`, 0 history rows end in `\`.

| 4 s into `G3000` | Head | Previous `b8a656f` |
|---|---|---|
| | ![](hold/head-7cddb49-G3000/t4-screen.png) | ![](hold/prev-b8a656f-G3000/t4-screen.png) |

**CPU** (median of 3 alternating runs, `nori` CPU from `/proc`, at 1000 / 2000 / 3000 lines; raw runs are in `perf/cpu-runs.txt`):

| First line of a one-paragraph answer | Parent `2b4a034` | Previous `b8a656f` | Head `7cddb49` |
|---|---|---|---|
| every line ends in `\` | 0.81 / 1.77 / 2.73 s | 2.37 / 7.58 / 13.09 s | **0.64 / 1.40 / 2.13 s** |
| unclosed `*` | 0.75 / 1.71 / 2.78 s | (not rerun) | 0.68 / 1.24 / 2.01 s |
| `pallet_count` | 0.74 / 1.69 / 2.79 s | (not rerun) | 0.75 / 1.22 / 2.04 s |
| `4*6` | 0.82 / 1.64 / 2.81 s | (not rerun) | 0.68 / 1.31 / 1.97 s |

Cost is now linear and at or below the parent for all four triggers. Absolute numbers are a little lower than in the previous pass, so compare columns within one table only.

## 3. Deterministic regression check (`RED-RESULTS.log`)
- `7cddb49`'s test `a_long_paragraph_opening_with_a_marker_rerenders_only_its_last_lines` passes at the head. When it is grafted onto the `b8a656f` implementation, it fails with `after "a hard break\\\n", a commit re-rendered 2000 lines`. So it detects the old unbounded hold. The three opener cases pass on `b8a656f` too, as expected, because `b8a656f` already fixed them.
- With `ae85c51`'s tests on the `b8a656f` implementation, `a_short_span_crossing_the_held_window_streams_like_the_final_render` and `a_long_run_of_hard_breaks_reaches_history_while_it_streams` fail. `a_long_run_of_hard_breaks_streams_like_the_final_render` passes, because `b8a656f` was only late, not wrong, at the end of a run.
- `HELD_LINES` does not exist before `b8a656f`, so the deterministic test cannot compile against older implementations. The CPU table above covers those.

## Kept separate: late `[label]:` definitions (Cliff's product decision)
This is unchanged. At width 40 with 5-char chunks, "Run the installer next." is printed twice on the parent, on `b8a656f` and on the head. It is printed once in the one-chunk render (`narrow/lateref-head-7cddb49-*`). This is not counted against the PR.

## Stack, CI and tests
- Chaining: `main` ← #852 `1d1c02a` ← #853 `2b4a034` ← #854 `7cddb49` ← #855 `fb49d81` ← #856 `06f591b`. Each PR's base branch is its parent's branch, and each head's history includes its parent.
- `git range-diff`: #854's first four commits are `=` to `b8a656f`; `ae85c51` and `7cddb49` are new. #855 and #856 are `=` to `8fe5637` / `fc96d84` (all four commits).
- CI: all 5 checks (Linux and macOS checks and lint, cargo-deny) passed on each exact head.
- At the final head `06f591b`: nori-tui passed 2068 with 0 failures, and tui-pty-e2e passed 391 with 0 failures (`SUITES-06f591b.log`).
