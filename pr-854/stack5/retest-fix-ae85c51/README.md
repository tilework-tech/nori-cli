# #854 retest fixes: spans across the held window, hard-break runs

PR head `7cddb49`: the fix `ae85c51` on the retested `b8a656f`, plus a test-only commit (see Tests). Actual parent: #853 head `2b4a034`.
Binaries were built from `9f62d1b`. It has the same product code as `7cddb49` (`git diff 9f62d1b 7cddb49 -- ':!*tests.rs' ':!*settled.rs'` is empty; `settled.rs` differs only in unit-test rustfmt).
The retested head `b8a656f` was captured too.

All data is synthetic: `kit/md-span-probe.md` and `kit/*-gen.md`, streamed by `mock_acp_agent`. Real `nori` (release, debug assertions) ran in tmux, and Ghostty Web rendered the PNGs.
Rerun: build each label with `kit/build.sh <sha> <label>` (`parent854`=2b4a034, `head854`=b8a656f, `fixed854`=ae85c51 or 9f62d1b), then `TUI_SCRIPTS=<tui-puppeteering-with-tmux> kit/r3-all.sh <outdir>`. Place the kit files where `build.sh` and `run.sh` expect them (`~/org/workspace/cli/.worktrees/s5v-kit`, corpora under `perf-corpora/`).

## Fixes
1. **A span whose closer has arrived settles whole.** The 8-line window could cut between an emphasis or code span and its closer, so the first line was committed with a literal marker. At width 40 a wrapped row was also lost. The cut now moves back to the line the span opens on.
2. **Hard-break runs reach history.** A line ending in `\` waited until its paragraph ended, so a run of them reached history only at the end, and every commit re-rendered the run. Now it settles once the next line continues the paragraph. It is rendered without the backslash, because the renderer draws hard and soft breaks alike, as a new line. The stream checkpoint follows it.

## Narrow width: streamed vs one-chunk render (`narrow/`)
`md-span-probe.md` holds four probes:
1. A 2-line emphasis in a 4-line paragraph.
2. A 14-line paragraph whose emphasis and code span each close on the next line.
3. 12 hard-break lines.
4. An emphasis closed 9 lines after it opens (the documented trade-off).

Differing answer lines in scrollback (`kit/compare_answer.py`, added/removed):

| Width | chunk | Parent `2b4a034` | Retested `b8a656f` | Head |
|---|---|---|---|---|
| 24 | 1 / 3 / 7 | 16 / 16 / 15 | 4 / 3 / 3 | **1 / 1 / 1** |
| 40 | 1 / 3 / 7 | 16 / 16 / 15 | 4 / 4 / 4 | **1 / 1 / 1** |

The head's one remaining line is probe 4's opener line, `opens *a highlight`, which keeps its literal `*`. That is the documented case of a span closing more than 8 lines after it opens. The retested head also lost probe 2's `ends on row six right after that one` row at width 40.

| Width 40, 3-char chunks | Retested `b8a656f` | Head | One-chunk render |
|---|---|---|---|
| final screen | ![](narrow/head854-w40-c3/2-final-screen.png) | ![](narrow/fixed854-w40-c3/2-final-screen.png) | ![](narrow/fixed854-w40-c100000/2-final-screen.png) |

| Width 24, 3-char chunks | Retested `b8a656f` | Head | One-chunk render |
|---|---|---|---|
| final screen | ![](narrow/head854-w24-c3/2-final-screen.png) | ![](narrow/fixed854-w24-c3/2-final-screen.png) | ![](narrow/fixed854-w24-c100000/2-final-screen.png) |

## History while streaming (`hold/`, 3 s into a 1000-line answer, 100×40)
| Answer | Parent | Retested `b8a656f` | Head |
|---|---|---|---|
| every line ends in `\` (`G1000`) | 69 rows, last reply 68 | 10 preview rows only (replies 652–661), nothing in history | **69 rows, last reply 68** |
| unclosed `*` first (`B1000`) | 68 rows | 69 rows | 68 rows |

![](hold/fixed854-G1000-gen/mid-screen.png)

## CPU: median `nori` CPU, 3 runs each (`perf/`)
`/proc/<pid>/stat` for one streamed answer, 16-char chunks 1 ms apart, at 100×40. Raw runs are in `perf/perf-raw.txt`.

| One-paragraph answer | Lines | Parent `2b4a034` | Head |
|---|---|---|---|
| plain | 1000 / 2000 / 3000 | 0.69 / 1.29 / 1.96 s | 0.62 / 1.27 / 1.96 s |
| `pallet_count` first | 1000 / 2000 / 3000 | 0.76 / 1.63 / 2.74 s | 0.68 / 1.30 / 2.07 s |
| `4*6` first | 1000 / 2000 / 3000 | 0.94 / 1.61 / 2.52 s | 0.73 / 1.27 / 1.84 s |
| unclosed `*` first | 1000 / 2000 / 3000 | 0.78 / 1.65 / 2.84 s | 0.70 / 1.32 / 1.94 s |
| every line ends in `\` | 1000 / 2000 / 3000 | 0.77 / 1.65 / 2.76 s | 0.64 / 1.31 / 2.07 s |

For scale, the retest measured `b8a656f` at 3.06 / 8.75 / 15.49 s for the hard-break case on its own machine.

## Tests
- New, failing first on `b8a656f`:
  - `a_short_span_crossing_the_held_window_streams_like_the_final_render`: widths None/24/40, per line plus 10 chunkings, styled lines compared after every chunk.
  - `a_long_run_of_hard_breaks_reaches_history_while_it_streams`.
  - The hard-break case of the marker cost test: 32.5 s vs 8.2 s before the fix. On shared CI runners that timing test overlapped the plain-text timing test, and both missed their 3x bound on linear code (locally both are 2.0x). In `7cddb49` it became a deterministic `a_long_paragraph_opening_with_a_marker_rerenders_only_its_last_lines`: each commit re-renders at most 16 lines of a 2,000-line paragraph. It fails with 2,000 lines under the old backslash backoff or the old opener rule.
  - `the_cut_never_splits_a_construct_whose_closer_has_arrived`.
- Guarding (passes on both): `a_long_run_of_hard_breaks_streams_like_the_final_render`, and escaped `\\` stays text in `render_source`.
- At stack head `06f591b`: nori-tui 2068 passed with 3 ignored, and across nori-tui, nori-harness, nori-acp-host and tui-pty-e2e 3168 passed, 0 failed. CI passed 5/5 on all five PRs.
- `exit_reaps_in_flight_preparation` (process reaping at exit) failed 2 of 5 runs during this work (1 of 3 when run alone) and passed in the final full run. It is unrelated to this stack.

## Still open
- **Documented trade-off:** an emphasis, code span or link closed more than 8 lines after it opens, or a setext underline after more than 8 lines, streams as written until reflow. Probe 4 shows this.
- **Cliff's decision:** a late `[label]:` definition, including the narrow-width duplicate line. Unchanged.
