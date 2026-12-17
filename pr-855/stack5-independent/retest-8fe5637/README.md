# #855 retest after the restack

**Verdict: pass, unchanged.** Head `8fe5637`, base `b8a656f` (#854's head, an ancestor). CI passed all 5 checks on `8fe5637`.

`git range-diff 90ac254..1f12765 b8a656f..8fe5637` shows every commit as `=`, so the patches are identical to the reviewed `1f12765`. Below this PR, only `nori-rs/tui` changed: the history span-style merge in #853 and the streamed-Markdown hold in #854. This PR's real-terminal results from the first review (`../README.md`) still apply and were not rerun.

Rerun at the final head `fc96d84`: `cargo test -p nori-tui` passed 2063 and `tui-pty-e2e` passed 391, with 0 failures (`pr-852/stack5-independent/kit-retest/SUITES-fc96d84.md`). `nori-harness` and `nori-acp-host` were not rerun, because no change below this PR touches them.

```mermaid
flowchart LR
  A[1f12765 reviewed] -- range-diff all '=' --> B[8fe5637]
  C[#853/#854 tui-only changes] --> B
  B --> D[CI 5/5 + nori-tui 2063 + e2e 391 at fc96d84]
```
