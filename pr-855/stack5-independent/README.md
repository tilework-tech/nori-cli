# #855 independent verification: refusal reasons

**Verdict: pass.** Verified head `1f12765` against its parent `90ac254`.
The restack only moved this PR: `range-diff` against `641644f` shows the patch unchanged.

The agent is independent of the PR's mock. `kit/refuse_agent.py` (in `pr-852/stack5-independent/kit/`) advertises a Model option and a Thought Level option.
It refuses each change with a synthetic JSON-RPC error:
- **reason** case:
  - model: `-32603 "Internal error"` with `data.details` set
  - effort: `-32000` with a message
- **noreason** case: `-32603 "Internal error"` and `-32603 ""`

Each case ran in real `nori`, `nori-tui` and `nori attach` (to a `nori host`) in tmux at 100×30. Each run did `/model` → Orbit Swift, then `/config` → Thought Level → High.

| Entry point | Before (`90ac254`) | After (`1f12765`) |
|---|---|---|
| `nori`, reason | ![](854-nori-reason/1-after-refusals.png) | ![](855-nori-reason/1-after-refusals.png) |
| `nori-tui`, reason | ![](854-nori-tui-reason/1-after-refusals.png) | ![](855-nori-tui-reason/1-after-refusals.png) |
| `attach`, reason | ![](854-attach-reason/1-after-refusals.png) | ![](855-attach-reason/1-after-refusals.png) |
| `attach`, no reason | ![](854-attach-noreason/1-after-refusals.png) | ![](855-attach-noreason/1-after-refusals.png) |

## Findings
- **Before:**
  - `nori` and `nori-tui` show `Failed to set Model: Failed to set ACP session config option`, with no reason, for both model and effort.
  - `attach` shows the message plus raw pretty-printed `data` JSON. With no message, it shows the bare `-32603`.
- **After:** all three show one line each:
  - `Couldn't switch Model to Orbit Swift: <reason>`
  - `Couldn't switch Thought Level to High: <reason>`
  - Generic or empty messages fall back to `the agent gave no reason (error -32603)`.
- In every case `/model` still marks `Orbit Standard (current)` afterwards (`*/2-model-picker-after.txt`).

## Tests and CI
- CI passed all 5 checks on `1f12765`.
- `config_refusal.rs` with this PR's mock fails on `90ac254` (2/2; see `kit/fail-on-parent.sh`).
- Full suites at final head `6d88e35` passed, including acp-host 148 and harness 560.
