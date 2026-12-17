# #852 retest: description correction only

**Verdict: pass, unchanged.** The head is still `1d1c02a` and its base is `main` (`6273b9c`, an ancestor). CI passed all 5 checks on `1d1c02a`.

The corrected PR description now says all three new tests fail on `main`, and that the two streaming tests fail there because the vt100 emulator drops scrolled rows, while real tmux keeps them. That matches the first review (`../README.md`, `kit/fail-on-parent.sh`). It also now says the first proof compared `main` with that day's stack head.

No code changed, so the first review's terminal captures still apply and were not rerun.

```mermaid
flowchart LR
  A[1d1c02a code unchanged] --> B[first-review captures reused]
  C[PR description corrected] --> D[matches first-review finding]
```
