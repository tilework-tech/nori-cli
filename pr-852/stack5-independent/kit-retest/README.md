# Retest kit (second pass, Dec 17 2026)

This kit extends `../kit/`. All inputs are synthetic.
- `build.sh <sha> <label>`: release build with debug assertions (needed for `mock_acp_agent`), installed into `s5v-bins2/<label>`.
- `run2.sh`: like `kit/run.sh`, with color depth set by `S5V_TERM` / `S5V_COLORTERM`.
- `s853c.sh`, `s853matrix.sh`, `check853.py`: diff emphasis across truecolor, 256 and 16 colors, dark and light, in the approval popup, history and scrollback.
- `render-light.sh`: Ghostty render using the light pane colors (a copy of the renderer with `S5V_BG` / `S5V_FG` added to its theme).
- `md-hold.md`, `s854sweep.sh`, `cmp854.py`: streamed vs one-chunk scrollback at widths 24/40.
- `make-perf-corpora.py`, `s854perf-matrix.sh` (uses `kit/s854perf.sh`): CPU matrix.
- `s854hold.sh`: mid-stream history and screen capture.
- `tests-and-red.sh`: final-head suites, plus new tests run against the reverted implementation.
