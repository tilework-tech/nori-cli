# #852 independent verification: popups over the transcript

**Verdict: pass.** Verified head `1d1c02a` against its parent `main` `6273b9c`.

All data is synthetic: mock ACP agent, `synthetic row NN` answer, temp homes under `/tmp/s5v`.
Real `nori` ran in tmux at 80×24. Ghostty Web rendered the PNGs from `tmux capture-pane -e`.
Builds used release, no LTO, with debug assertions so the mock agent is available. See `kit/build.sh`.

| Scenario | Before (`6273b9c`) | After (`1d1c02a`) |
|---|---|---|
| Idle: 40 rows of history, `/` open | ![](main-idle/2-popup-open.png) | ![](852-idle/2-popup-open.png) |
| Idle: popup closed | ![](main-idle/4-popup-closed.png) | ![](852-idle/4-popup-closed.png) |
| Streaming: popup closed mid-stream | ![](main-close/4-popup-closed.png) | ![](852-close/4-popup-closed.png) |
| Streaming + Ctrl+L ×2 with popup open, then closed | ![](main-ctrll/4-popup-closed.png) | ![](852-ctrll/4-popup-closed.png) |

## Findings
- Close restores the screen. Before the change, closing left 12 blank rows and the view shifted (`main-idle/4-popup-closed.txt`). After it, the same rows are back in place.
- Streaming with the popup open, and an Ctrl+L round trip with the popup open: the final tmux scrollback (`*/6-final-with-scrollback.txt`) has rows 01–40 once each, in order. No popup text or status line leaks into scrollback.
- While the popup covers history, newly streamed rows wait under it and appear when it closes (`852-close/2-popup-open.txt`). This matches the stated trade-off.
- Ctrl+L stays the `/screen` toggle. No repaint key was added, as stated.

## Tests and CI
- CI passed all 5 checks on `1d1c02a`.
- `popup_cover.rs` fails on `main` (all 3 tests; see `kit/fail-on-parent.sh`). The PR said the 2 streaming tests already passed on `main`. In my release build they fail the "newest rows present" assertion, because the vt100 test emulator drops rows that scroll out of a region. Real tmux kept every row on `main`. That is a gap in the test claim, not in the product.
- Full suites at the final stack head `6d88e35`: nori-tui 2061, nori-harness 560, nori-acp-host 148, tui-pty-e2e 391. All passed.

## Proof provenance
The author's proof compares `main` with an unnamed "stack head", not with `1d1c02a`. These captures are against `1d1c02a` itself.

`kit/` is the reusable rerun kit for this whole stack (launcher, synthetic agents, scenarios, corpora).
