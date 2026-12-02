# PR #835 independent verification at 526a46df

Synthetic data only: folder `/tmp/harbor-verify` (one README), mock ACP agent
(`agent = "mock-model"`), a fresh `NORI_HOME` per scenario, and stub
`nori-skillsets` / `nori-ai` shell scripts in `scripts/stubs/`. Every launch is
a real, sequential launch of the debug `nori` binary in tmux at 120×40 under
`env -i`. No `notices.json` was pre-seeded. Clean PATH is
`<build>:/usr/local/bin:/usr/bin:/bin`, where neither binary exists.

Ghostty Web leaves `〉` and `▎` blank in `screen.png`; `screen.txt` shows them.
Each capture directory also holds the `notices.json` written by that launch.

```mermaid
flowchart LR
  L[even launch, not ×10] --> P{nori-skillsets or nori-ai on PATH?}
  P -- no, unseen --> S[skillsets tip, marked seen]
  P -- yes --> N[next unseen tip, skillsets stays unseen]
  S --> X[never offered again]
  N --> L
```

| Scenario | Launch | PATH | Tip shown | `tips_shown` after | Result |
|---|---|---|---|---|---|
| A-clean | 1 | clean | none | `[]` | pass: header ends at Agent row |
| A-clean | 2 | clean | skillsets (exact text) | `["skillsets"]` | pass |
| A-clean | 3 | clean | none | `["skillsets"]` | pass |
| A-clean | 4 | clean | sessions | `["skillsets","sessions"]` | pass: once only |
| B-skip-then-clean | 1 | + `nori-skillsets` | none | `[]` | pass: no header hint |
| B-skip-then-clean | 2 | + `nori-skillsets` | sessions | `["sessions"]` | pass: skipped |
| B-skip-then-clean | 3 | clean | none | `["sessions"]` | pass |
| B-skip-then-clean | 4 | clean | skillsets | `["sessions","skillsets"]` | pass: eligible after skip |
| C-nori-ai | 2 | + `nori-ai` only | sessions | `["sessions"]` | pass: legacy name skips |
| baseline-main-0fc20658 | 1–2 | clean | sessions on 2 | `["sessions"]` | old header hint present |

Tip text in A-clean/launch2/screen.txt:
`Run npx nori-skillsets init to start managing your agent's skills and instructions as skillsets.`

Rows under the header (from `screen.txt`, `|` marks line end):

main 0fc20658, launch 2:

```
  Agent        Mock ACP|
|
|
  Run 'npx nori-skillsets init' to set up Nori AI enhancements|
|
• Mock ACP options: …|
```

PR 526a46df, launch 2:

```
  Agent        Mock ACP|
|
• Mock ACP options: …|
```

Reproduce: `bash scripts/launch.sh <bin-dir> <session> <nori-home> <extra-path-dir|-> <out-dir> <expect-regex>`.

## Tests at 526a46df (local, clean PATH)

- `cargo test -p nori-tui --lib launch_notices`: 13 passed.
- `cargo test -p tui-pty-e2e --lib` (normalizer unit tests): 38 passed.
- `cargo test -p tui-pty-e2e --no-fail-fast` (full PTY suite, 53 targets use the changed normalizer): 70 targets, 378 passed, 0 failed.
