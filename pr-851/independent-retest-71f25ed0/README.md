# Independent retest: nori-cli #850 (c258300b) and #851 (71f25ed0)

All prompts, replies and session names are synthetic. Runs used the real debug
`nori` binary built from 71f25ed0 in tmux at 120×40, with one isolated
`NORI_HOME` per scenario (`s1` to `s5`). Two separate ACP implementations took part:

- `mock-acp-agent` built from the same head. Fork, load, a 2-chunk load replay,
  permission requests, thoughts, tool calls with output, fork refusal and
  new-session failure are switched on through the `kit/*.env` files.
- ElizACP 12.0.0, which advertises neither `session/fork` nor `loadSession`.

`s6main` repeats a plain resume test on `main` 6273b9c3 to set the baseline.
`wire/` holds every JSON-RPC line Nori wrote to each agent's stdin.
`kit/prompts.py` and `kit/dump.py` print the prompt text and a transcript summary.
The PNGs are Ghostty Web renders of the `.ansi` files beside them. The cards
(03, 04, 06, 12, 13, 15, 16) render text extracted from `wire/` and the transcripts.

No real model ran. The real-adapter facts below come only from `initialize`.

```mermaid
flowchart LR
  P[busy parent on mock<br/>1 finished turn + pending approval] -- native fork+load --> N[native child<br/>finished history only, no replay]
  N -- carried --> E1[ElizACP: Turns 1-2]
  P -- carried --> E2[ElizACP: Turn 1]
  M[mock parent] --> G1[ElizACP] --> G2[mock] --> G3[ElizACP<br/>one header, Turns 1-4]
  C[carried child on ElizACP] -. resume, no load .-> R1 -. resume .-> R2
  R2 -- carried --> F[record keeps only R2's turn<br/>NEW FINDING]
```

| # | File | Result |
|---|---|---|
| 01 | `01-busy-parent-pending-approval` | Parent in mid-turn with partial text and a pending approval |
| 02 | `02-native-child-notice-after-start` | Native fork notice appears after the start. The load replay is shown live |
| 03 | `03-native-child-transcript` | Child transcript holds the finished turn and its own turn. No replay chunks, no busy turn |
| 04 | `04-records-from-native-child-and-busy-parent` | Native child → ElizACP carries turns 1–2. Busy parent → ElizACP carries turn 1 only |
| 05 | `05-busy-parent-carried-notice` | Notice: "1 finished turn (the unfinished last turn left out)" |
| 06 | `06-three-generation-record` | Third generation has one header, turns 1–4 and separate agent messages. A fake `[Turn 9]` line is indented. No reasoning or tool output |
| 07 | `07-native-refusal-error-only` | Refused `session/fork` shows only the error and the agent's reason. No transcript, agent shut down |
| 08 | `08-same-id-refusal-error-only` | A fork answered with the source ID is refused. No transcript |
| 09 | `09-no-finished-turn-refused` | No finished turn: refused with no `session/fork` call (the carried path is also refused) |
| 10 | `10-carried-start-failure-no-notice` | Target `session/new` fails: error only, no success notice, no transcript |
| 11 | `11-busy-parent-approves-and-continues` | Parent approves, finishes and continues. Its transcript stayed byte-identical through every fork and holds no child text |
| 12 | `12-two-noload-resumes-wire` | Each no-load resume of the carried child sends the record again ahead of the summary |
| 13 | `13-second-resume-summary-main-vs-head` | Preexisting on `main`: the second no-load resume summary drops the earlier user line |
| 14–15 | `14-…notice`, `15-fork-after-noload-resume-record` | **Finding:** after an ElizACP session is resumed, a fork to another agent carries only the turns made after the resume (1 of 3) |
| 16 | `16-fork-after-two-resumes-record` | Same finding through two resumes: the child's own turn and the first resumed turn are missing |
