# #854 after review: linear streaming for long paragraphs with markers

Head `b8a656f`. Actual parent: #853 head `2b4a034`.
The reviewed head was `90ac254`; its three commits were restacked unchanged onto `2b4a034`, plus one new commit.

## Change
An open paragraph now holds only its last 8 lines (and a line ending in a backslash, until the next line). Before, a paragraph whose first line held a possible inline opener (`pallet_count`, `4*6`, an unclosed `*`) waited whole until it ended, and every commit re-rendered all of it. The in-paragraph stream checkpoint now also follows settled lines past such characters; the cut is still checked against the full render.

Trade-off: an emphasis, code span or link that closes more than 8 lines after it opens streams as plain text until the reply is reflowed (Ctrl+T shows it resolved). This matches the existing 8-line limit for setext underlines.

## Performance
`nori` process CPU from `/proc/<pid>/stat` for one streamed answer (16-char chunks, 1 ms apart, 100×40), `kit/s854perf.sh` from `pr-852/stack5-independent/kit/`. Medians of 3 runs. Raw runs are in `perf/perf-raw.txt`; corpora are in `kit/*-gen.md` (one paragraph, first line with the marker).

| Answer (one paragraph) | Parent `2b4a034` | Head `b8a656f` | Reviewed stack `6d88e35` (from the review) |
|---|---|---|---|
| 1000 lines, `pallet_count` first | 0.79 s | 0.68 s | – |
| 2000 lines, `pallet_count` first | 1.77 s | 1.33 s | 8.34 s |
| 3000 lines, `pallet_count` first | 2.83 s | 2.25 s | – |
| 1000 lines, `4*6` first | 0.74 s | 0.66 s | – |
| 2000 lines, `4*6` first | 1.72 s | 1.46 s | 8.50 s |
| 3000 lines, `4*6` first | 2.81 s | 2.02 s | – |
| 1000 lines, unclosed `*` first | 0.72 s | 0.74 s | 2.97 s |
| 2000 lines, unclosed `*` first | 1.73 s | 1.43 s | 8.47 s |
| 3000 lines, unclosed `*` first | 2.86 s | 2.22 s | 14.32 s |
| 1000 plain lines | 0.78 s | 0.65 s | 0.88 s |
| 2000 plain lines | 1.32 s | 1.54 s | – |
| 1000-line list | 0.84 s | 0.88 s | 1.21 s |
| 500 short paragraphs | 0.42 s | 0.44 s | 0.58 s |

Wall time is the same for both (5.6 / 10.8 / 16.0 s), because the paced line drain sets it. The reviewed-stack column is the independent review's own measurement on its machine, for scale only.

## Correctness at narrow widths
The mock agent streams `md-corpus-nolateref.md` (emphasis and code spans across lines, a 3-line setext heading, lists with lazy continuation, ordered list, hard break). The reference is the same answer in one chunk.

| Width, 5-char chunks | Parent `2b4a034` | Head `b8a656f` |
|---|---|---|
| 24, streamed | ![](parent854-w24-c5/2-final-screen.png) | ![](head854-w24-c5/2-final-screen.png) |
| 24, one chunk | ![](parent854-w24-c100000/2-final-screen.png) | ![](head854-w24-c100000/2-final-screen.png) |
| 40, streamed | ![](parent854-w40-c5/2-final-screen.png) | ![](head854-w40-c5/2-final-screen.png) |
| 40, one chunk | ![](parent854-w40-c100000/2-final-screen.png) | ![](head854-w40-c100000/2-final-screen.png) |

Answer lines in scrollback that differ from the one-chunk render (`kit/compare_answer.py`, added/removed):

| | chunk 1 | 3 | 5 | 13 |
|---|---|---|---|---|
| parent, width 24 | | | 6/6 | |
| parent, width 40 | | | 5/5 | |
| head, width 24 | 0/0 | 0/0 | 0/0 | 0/0 |
| head, width 40 | | | 0/0 | |

## Late reference definition (Cliff's decision)
Unchanged and preexisting: at width 40 the link stays literal, and "Run the installer next." is printed twice, on both parent and head (`lateref-*-w40-c5/3-scrollback.txt`). The resolved link wraps onto more rows than the literal text did, so the lines after it shift and one is committed again. The ignored test `a_reference_defined_after_its_use_streams_like_the_final_render` now also covers the width-30 duplication, and `tui/docs.md` and `settled.rs` describe it.

## Tests
- New `a_long_paragraph_with_an_unclosed_marker_still_streams_before_it_ends` and `streaming_cost_stays_linear_when_a_long_paragraph_opens_with_a_marker` (8,000 vs 4,000 lines < 3×, for each of the three first lines). Both fail on the restacked `90ac254` content and pass on `b8a656f`.
- `held_preview_newest_rows` now holds 8 lines that wrap into 16 rows at 80 columns, since openers no longer hold 12 lines.
- At the final stack head `fc96d84`: nori-tui 2063 passed (3 ignored), and with nori-harness, nori-acp-host and tui-pty-e2e 3163 passed, 0 failed.
