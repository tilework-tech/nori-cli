# agy on PR #910 (2026-12-30)

Same commit (`0f6c33024`) and prompt as the [Claude and Codex rerun](README.md). `agy` 1.6.6, signed in with a Google account instead of the API key. One run.

| Child | Shell finished | Parent said "finished" | Row left the screen |
|---|---|---|---|
| DELTA-10 | 37.9 | 49.9 | 150 |
| CHARLIE-30 | 57.9 | 67.3 | 150 |
| BRAVO-60 | 88.9 | 96.2 | 150 |
| ALPHA-110 | 137.9 | 149.1 | 150 |

Times are seconds after the prompt was submitted.

- agy ran all four at once and collected every result correctly.
- **All four rows say "4 working" until the turn ends.** No child gets a `✓`.
- agy sends no completion for a child. `invoke_subagent` reports `completed` about 20 ms after launch. Child shell commands do appear, with the child's ID as a prefix, but nothing links that ID to its launch.
- Advertising `clientCapabilities.subagents` changes nothing: agy sent no `subagent_update` ([without](runs/pr910-agy/probe-capability-base.jsonl), [with](runs/pr910-agy/probe-capability-sub.jsonl)).
- The parent's "finished" messages are 8–42 s late on screen, the same delay as Claude.
- `/login` for agy only prints "Run agy in another terminal". `agy login --no-browser` gives a link and accepts a pasted code.

![At 109 s, two children have reported but the header says 4 working](screens/pr910-agy-1-finished-rows-still-working-110s.png)
