# Fix verification: nori-cli #850 / #851 after the independent review

All text is synthetic. These runs used the real debug `nori` binary built from the #851 head, driven in tmux at 120×40 with one isolated `NORI_HOME`. Two ACP implementations took part:

- `mock-acp-agent`: fork, load, load replay (2 chunks), permission and refusal toggled through its `MOCK_AGENT_*` variables.
- ElizACP 12.0.0: advertises neither `session/fork` nor `loadSession`.

`eliza-wire.jsonl` and `mock-wire.jsonl` hold the JSON-RPC lines Nori wrote to each agent. The `wire-*.txt` files are the prompt text of the relevant `session/prompt`.

| # | Capture / file | Shows |
|---|---|---|
| 01 | `cap-01-busy-parent` | Parent on mock in mid-turn, with a pending approval (kept open through 02 to 07) |
| 02 | `cap-02-native-child` | `--fork-to mock-model` (fork and load): native fork. The notice appears after the start. Load replay shows on screen. The child transcript holds the finished parent turn plus its own turn, with no replay chunks and no busy turn |
| 03 | `cap-03-…`, `wire-03-native-child-to-eliza.txt` | Native child → ElizACP as a carried fork: Turn 1 and Turn 2 only, with no busy turn and no replay text |
| 04 | `cap-04-busy-parent-carried` | Busy parent → ElizACP as a carried fork: 1 finished turn, "the unfinished last turn left out" |
| 05 | `cap-05-…`, `wire-05-resumed-eliza-child.txt` | `nori resume` of the ElizACP child (no load): `session/new`, and the record goes again ahead of the rebuilt summary. The new transcript keeps `forked_from` and `fork` |
| 06 | `cap-06-native-refusal` | Native fork refused by the agent: only the error with the agent's reason, no success notice, and no new transcript |
| 07 | `cap-07-no-finished-refusal` | Native fork of a session with no finished turn: refused before any `session/fork` call |
| 08 | `cap-08-parent-continues` | The parent approves its pending request, finishes, and continues. Its transcript holds no child text |
| 09 | `wire-09-chained.txt` | ElizACP child → mock: one header, "Turns 1 to 2 were carried…", then turns 1 to 3 numbered continuously |
