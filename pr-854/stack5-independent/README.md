# #854 independent verification: settled streamed Markdown

**Verdict: correctness passes for the stated cases; changes needed for performance.** Verified head `90ac254` against its parent `fb26e1e`.
Earlier heads were `afbcab7`, then the restack plus the setext follow-up.

All data is synthetic. The mock agent streams `kit/md-corpus.md` (in `pr-852/stack5-independent/kit/`). Real `nori` ran in tmux.
The "final render" reference is the same answer delivered in one chunk.

## Correctness: streamed scrollback vs final render
| Width 40, 5-char chunks | Before (`fb26e1e`) | After (`90ac254`) |
|---|---|---|
| Streamed | ![](853-w40-c5/2-final-screen.png) | ![](854-w40-c5/2-final-screen.png) |
| One-chunk reference | ![](853-w40-final/2-final-screen.png) | ![](854-w40-final/2-final-screen.png) |

Sweep without the late-definition section (`sweep/*/3-scrollback.txt`): lines that differ from the one-chunk render.

| chunk chars | 1 | 2 | 3 | 7 | 13 |
|---|---|---|---|---|---|
| before, width 24 | 12 | 12 | 12 | 12 | 8 |
| after, width 24 | **0** | **0** | **0** | **0** | **0** |
| before, width 40 | 10 | 10 | 10 | 10 | 8 |
| after, width 40 | **0** | **0** | **0** | **0** | **0** |

After the change, these all match the final render:
- emphasis and code spans across lines
- words split across chunks and wraps (the parent repeated "covering" at width 40)
- a three-line setext heading
- a hard break
- a list item with lazy continuation
- ordered lists

## Late `[ref]:` definition: preexisting, documented gap with a worse symptom
- At width 80 the link stays literal, which matches the PR's documented gap (`lateref-*-c5`).
- At width 40, **the following paragraph is printed twice** ("Run the installer next.") on both `main`-stack `fb26e1e` and `90ac254` (`lateref40-*`). The resolved link wraps into more rows than the streamed line, and the tail is re-emitted.
- This is preexisting and not introduced here. `tui/docs.md` says lines "can still change", but it should also mention duplication, or the fix should cover it. The ignored test `a_reference_defined_after_its_use_streams_like_the_final_render` covers the literal-link part only.

## Performance (regression)
`nori` process CPU from `/proc/<pid>/stat` during one streamed answer (16-char chunks, 1 ms apart, 100×40).
`perf/perf.txt` has 3 runs each (median shown). `perf/perf-scale*.txt` has single runs.

| Answer | fb26e1e (before) | 90ac254 | 6d88e35 (final) |
|---|---|---|---|
| 1000 plain lines, one paragraph | 0.90 s | 0.87 s | 0.88 s |
| 1000 lines, list | 1.08 s | 1.20 s | 1.21 s |
| 500 short paragraphs | 0.58 s | 0.57 s | 0.58 s |
| 1000 lines, first line has an unclosed `*` | 1.02 s | **2.94 s** | **2.97 s** |
| 2000 lines, unclosed `*` | 2.18 s | – | **8.47 s** |
| 3000 lines, unclosed `*` | 3.35 s | – | **14.32 s** |
| 2000 lines, first line has `pallet_count` | 2.02 s | – | **8.34 s** |
| 2000 lines, first line has `4*6` | 1.98 s | – | **8.50 s** |

- Plain, list and many-paragraph answers are unchanged. That covers the CI timing test.
- A paragraph whose first line contains a possible inline opener costs super-linear CPU in its length: 2.9 → 8.5 → 14.3 s for 1k → 2k → 3k lines, about 4× the parent at 2000 lines.
- Common triggers are a `snake_case` word or `a*b`. At 3000 lines nori uses about 90% of a core.
- Wall time has not grown yet, because the paced line drain dominates on this machine. Slower machines or faster streams would lag.
- `streaming_cost_grows_linearly_with_message_length` streams plain lines only, so it misses this case.

## Tests and CI
- CI passed all 5 checks on `90ac254`.
- Full suites at final head `6d88e35` passed: nori-tui 2061, e2e 391.
