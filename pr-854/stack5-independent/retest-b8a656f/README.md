# #854 independent retest: 8-line hold (`b8a656f`)

**Verdict: changes needed.** Head `b8a656f`, parent `2b4a034` (#853). The reviewed head was `90ac254`.
The reported performance regression is fixed for the three reported triggers. The new hold adds two gaps that the PR does not state:
1. A short multi-line emphasis or code span can lose a line in scrollback.
2. A run of lines ending in `\` is still held without limit.

All data is synthetic. Real `nori` ran in tmux against `mock_acp_agent` (`MOCK_AGENT_RESPONSE`). Scripts are in `pr-852/stack5-independent/kit-retest/`. The "final render" reference is the same answer delivered in one chunk.

## Performance: median `nori` CPU, 3 runs each
CPU comes from `/proc/<pid>/stat` for one streamed answer (16-char chunks, 1 ms apart, 100×40). Parent and head runs alternated. Raw runs are in `perf/cpu-runs.txt`.

| First line of a one-paragraph answer | Lines | Parent `2b4a034` | Head `b8a656f` |
|---|---|---|---|
| unclosed `*` | 1000 / 2000 / 3000 | 1.00 / 2.17 / 3.76 s | 0.91 / 1.83 / 2.69 s |
| `pallet_count` | 1000 / 2000 / 3000 | 0.99 / 2.33 / 3.69 s | 0.90 / 1.85 / 2.74 s |
| `4*6` | 1000 / 2000 / 3000 | 0.99 / 2.22 / 3.58 s | 0.90 / 1.81 / 2.74 s |
| plain | 1000 / 2000 / 3000 | 0.88 / 1.80 / 2.67 s | 0.92 / 1.85 / 2.68 s |
| **every line ends in `\`** (new probe) | 1000 / 2000 / 3000 | 1.01 / 2.21 / 3.68 s | **3.06 / 8.75 / 15.49 s** |

- For comparison, the first review measured `6d88e35` with an unclosed `*` at 2.97 / 8.47 / 14.32 s. The three reported triggers are now linear and at or below the parent.
- Lines ending in `\` are still super-linear. `open_paragraph_cut` moves the cut back over every consecutive line ending in `\`, so nothing in such a run settles.

## Bounded hold, mid-stream (`hold/`, 3 s into a 1000-line answer)
| Answer | Parent rows in history | Head rows in history | Head screen |
|---|---|---|---|
| unclosed `*` (`B1000`) | 69 | 69 | ![](hold/head-b8a656f-B1000/mid-screen.png) |
| every line ends in `\` (`G1000`) | 70 | **0**, only the 10-row preview (reply 652–661) | ![](hold/head-b8a656f-G1000/mid-screen.png) |

For an opener paragraph, the hold is bounded: history advances like the parent's. For a run of lines ending in `\`, nothing reaches history until the paragraph ends.

## Narrow width: streamed vs final render (`narrow/`)
Counts are differing answer lines in tmux scrollback, from `cmp854.py`, streamed vs the one-chunk render of the same build.

| Corpus, width | chunk | Parent `2b4a034` | Reviewed `90ac254` | Head `b8a656f` |
|---|---|---|---|---|
| first-review corpus, 24 | 3 / 7 | 12 / 12 | 0 / 0 | **0 / 0** |
| first-review corpus, 40 | 3 / 7 | 10 / 10 | 0 / 0 | **0 / 0** |
| `md-hold.md`, 24 | 1 / 3 / 7 | 32 each | 0 each | **10 each** |
| `md-hold.md`, 40 | 1 / 3 / 7 | 30 each | 0 each | **11 each** |

`md-hold.md` probes:
1. A 4-line paragraph with a 2-line emphasis: matches the final render.
2. A long paragraph with lazy `2.` and indented continuation lines: matches.
3. An emphasis closed 9 lines after it opens: streams literal `*`. This is the PR's documented trade-off.
4. 11 hard-break lines: match.
5. **A 14-line paragraph with an emphasis and a code span, each closed on the next line: does not match.** This is not covered by the documented trade-off (more than 8 lines).

| Width 40, 3-char chunks | Streamed head | One-chunk head |
|---|---|---|
| probes 3–5 | ![](narrow/hold-head-b8a656f-w40-c3/2-final-screen.png) | ![](narrow/hold-head-b8a656f-w40-c100000/2-final-screen.png) |

In probe 5 at width 40, the head prints `line three opens *a short emphasis` / `that` and **drops the row `closes on line four two lines later`**. It also leaves a literal backtick on line five.
- Cause: the 8-line window slides past line three while its closer is already on line four. The settled prefix is rendered without the closer, so it gets a literal `*` and one more wrapped row. The later full render skips by committed row count, so one row is lost.
- The parent drops the same row. `90ac254` did not, because it held the paragraph from the opener line.
- This is new relative to the reviewed head and contradicts the stated guarantee. At width 24 the wrap count happens to match, so only the literal markers show.
- A fix could keep the cut out of any inline construct whose closer has already arrived. Constructs still open past 8 lines would stay plain.

## Separate from this retest's findings
- **Late `[label]:` definition, Cliff's open decision:** unchanged. At width 40, "Run the installer next." is printed twice on both the parent and the head (`narrow/lateref-*`). `b8a656f` now documents this in `tui/docs.md` and `settled.rs`.
- The >8-line construct and setext cases (probe 3) are the PR's documented trade-off, not a regression.

## Tests and CI
- CI: all 5 checks passed on `b8a656f`.
- The first three commits are patch-identical to the reviewed ones (`git range-diff` `=`), and `b8a656f` is new.
- At the final head `fc96d84`: `cargo test -p nori-tui` passed 2063 and `tui-pty-e2e` passed 391, with 0 failures.
- New tests, with `settled.rs` and `split.rs` reverted to `253082862`: see `RED-RESULTS.md`.
- None of the new tests cover a construct that straddles the cut inside a paragraph longer than 8 lines, or a run of lines ending in `\`.
