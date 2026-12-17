# Retest kit, third pass (#854 at `7cddb49`)
Extends `../kit/` and `../kit-retest/`. All inputs are synthetic. Binaries come from `../kit-retest/build.sh`.
- `sweep3.sh`, `s854.sh`: `md-hold.md` at widths 24 and 40, chunks 1/3/7/16 and one chunk, with styled (ANSI) scrollback.
- `cmp854.py`: text diff of answer rows. `cmpansi.py`: the same diff, with per-character style (SGR, ignoring default-color codes).
- `hold3.sh`: history and screen 2, 4 and 6 s into a stream. `perf3.sh`: median CPU matrix (uses `../kit/s854perf.sh` and the `kit-retest` corpora).
- `red3.sh`, `graft.py`: run `7cddb49`'s deterministic test and `ae85c51`'s new tests against the `b8a656f` implementation.
- `suites3.sh`: nori-tui and tui-pty-e2e at the final head.
