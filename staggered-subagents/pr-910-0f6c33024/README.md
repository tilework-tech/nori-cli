# PR #910 live rerun (2026-12-30)

Tested commit: `0f6c33024c2015593d646a1f649501531b4c5b69` (debug build). Same [prompt](../prompt.txt), [scripts](../scripts) and sign-ins as the [first acceptance run](../README.md): real signed-in turns in the interactive TUI, with four native subagents sleeping 110, 60, 30 and 10 seconds.

| Check | Claude Code (2 runs) | Codex (1 run) |
|---|---|---|
| Four children overlapped | Pass | Pass |
| Rows stay live until each child reports | Pass | Pass |
| One completion per child, correct time and order | Pass | Pass (duplicate gone) |
| Child's own result under its `✓` | Pass | Not sent by the adapter |
| No raw launch, hand-back or `Complete subagent` text | Pass | Pass |
| Parent messages in order, separate, not split by a `✓` | Pass | Pass |
| Parent messages shown promptly | **Fail**: 20–50 s late, same as `main` | Pass for progress messages: about 1 s |
| agy | Not run: Google still returns 402 | |

## Remaining problem: Claude's parent messages wait for the next child

| Parent message | Sent | Shown | Late by | Late by, run 2 |
|---|---|---|---|---|
| "DELTA-10 has finished" | 16.9 | 37.3 | 20 s | 20 s |
| "CHARLIE-30 has finished" | 37.2 | 67.3 | 30 s | 30 s |
| "BRAVO-60 has finished" | 67.0 | 117.3 | 50 s | 50 s |

"BRAVO-60 has finished. Only ALPHA-110 is still outstanding" first appears in the same screen sample as ALPHA-110's `✓`. The PR lists this as a known limit. It is not a regression: `main` was 19, 30 and 48 s late. The PR head does fix the worse behavior at `9fbdd2d6c`, where these messages waited for the end of the turn and ran together.

The child's own `✓` and result do appear on time, within about 1 s of reaching Nori. Codex avoids the delay because it starts a `wait` call after each message, which pushes the text to the screen.

![At 100 s, the BRAVO-60 message sent at 67 s is not shown](screens/pr910-claude-2-bravo-message-waiting-100s.png)

## Child times

Seconds after the prompt was submitted. "Result" is when the child's completion reached Nori on the ACP wire. The screen was sampled once per second.

| Run | Child | Shell | Result | `✓` shown | Time on the `✓` |
|---|---|---|---|---|---|
| Claude 1 | DELTA-10 | 5.2–15.2 | 16.4 | 17.3 | 0:13 |
| | CHARLIE-30 | 5.4–35.4 | 36.6 | 37.3 | 0:34 |
| | BRAVO-60 | 5.4–65.4 | 66.5 | 67.3 | 1:04 |
| | ALPHA-110 | 5.3–115.4 | 116.5 | 117.3 | 1:55 |
| Claude 2 | DELTA-10 | 5.6–15.6 | 16.6 | 17.2 | 0:13 |
| | CHARLIE-30 | 5.4–35.4 | 36.4 | 37.2 | 0:33 |
| | BRAVO-60 | 5.5–65.5 | 66.6 | 67.2 | 1:05 |
| | ALPHA-110 | 5.5–115.5 | 116.7 | 117.2 | 1:55 |
| Codex | DELTA-10 | 18.6–28.6 | 30.0 | 30.3 | 0:15 |
| | CHARLIE-30 | 15.2–45.3 | 47.8 | 48.3 | 0:36 |
| | BRAVO-60 | 11.5–71.6 | 73.6 | 74.3 | 1:06 |
| | ALPHA-110 | 8.3–118.4 | 119.9 | 120.3 | 1:55 |

![Four live rows](screens/pr910-claude-1-four-live-14s.png)
![Claude final screen](screens/pr910-claude-3-final.png)
![Codex prints each completion once](screens/pr910-codex-1-single-completions-60s.png)

Videos at 6x speed: [Claude](screens/pr910-claude-6x.mp4), [Codex](screens/pr910-codex-6x.mp4)

## Versions

`claude-agent-acp` 0.120.1 with `claude-sonnet-5-6`; `codex-acp` 2.18.0. Codex used `[agents] max_concurrent_threads_per_session = 6`. Nori ran with `--yolo` in a clean environment.

## Not covered

- Both adapters kept the turn open until the last child reported, so results after the end of a turn, cancelled turns and early-settled turns were not exercised live.
- Child permission prompts were not exercised.

`scripts/correlate.py` was corrected in this commit: it missed live rows whose activity text contained `start=`. That changes only `tui_row_first` and `tui_row_last`. The first run's README does not use those fields.
