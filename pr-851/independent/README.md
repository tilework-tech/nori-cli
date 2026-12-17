# Independent verification: nori-cli #850 (6e13294b) and #851 (37769e25)

All conversation text, prompts, and agent replies are synthetic. Runs used the
real debug `nori` binary from 37769e25 in tmux (120×40), an isolated
`NORI_HOME` per scenario, and two distinct ACP implementations:

- `mock-acp-agent` (built from the PR head; fork, load, replay, permission and
  slow streaming toggled through its `MOCK_AGENT_*` variables)
- ElizACP 12.0.0 (`cargo install elizacp`; advertises neither `session/fork`
  nor `loadSession`)

`eliza-tee.sh` and `mock-tee.sh` record the JSON-RPC lines Nori writes to each
agent's stdin. `lib.sh` holds the tmux helpers. PNGs are Ghostty Web renders of
the `.ansi` captures next to them.

```mermaid
flowchart LR
  P[parent on mock<br/>2 finished turns] -- "--fork-to elizacp<br/>carried" --> C[child on ElizACP]
  C -- "--fork-to mock-model<br/>carried, inherits record" --> G[grandchild on mock]
  P -- "--fork-to mock-model<br/>fork+load: native" --> N[native child]
  N -- "--fork-to elizacp" --> X[record repeats load replay<br/>and, for a busy parent,<br/>the unfinished turn]
  C -. "resume (no load)" .-> R[summary drops<br/>the parent record]
```

| # | Capture | Shows |
|---|---|---|
| 01 | `01-carried-mock-to-elizacp-notice.png` | Carried-fork notice (2 finished turns) |
| 02 | `02-carried-wire-once.png` | Record sent once with the first prompt; none later; no reasoning or tool output on the wire |
| 03 | `03-native-fork-notice.png` | Same agent with fork+load uses `session/fork` then `session/load` |
| 04 | `04-native-child-records-load-replay.png` | Finding: native child transcript keeps seeded parent entries and the agent's load replay |
| 05 | `05-refusal-notice-then-error.png` | Finding: success notice printed before a refused native fork's error |
| 06 | `06-active-parent-inflight.png` | Parent mid-turn with a pending approval |
| 07 | `07-active-parent-carried-notice.png` | Carried fork of the busy parent leaves the unfinished turn out |
| 08 | `08-native-child-leaks-unfinished-turn.png` | Finding: the busy parent's unfinished turn reaches a later carried fork as "finished" |
| 09 | `09-resumed-carried-child-loses-record.png` | Finding: resuming a carried child on a no-load agent sends only the child's own turns |
