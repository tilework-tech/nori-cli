# Staggered subagents: live TUI acceptance (2026-12-30)

**Newer run:** [PR #910 at `0f6c33024`](pr-910-0f6c33024/README.md). It fixes the failures below, except that Claude's parent messages are still 20–50 s late.

Real signed-in turns in the interactive Nori TUI (130x45 tmux). Every run used the same [prompt](prompt.txt): four native subagents, launched longest first, sleeping 110, 60, 30 and 10 seconds.

| Harness | Harness result | `main` display | Fix branch display |
|---|---|---|---|
| Claude Code | 4 concurrent, all correct | **Fail**: all four show `✓` at 0:01–0:04 while still running | **Rows and results pass. Parent text fails** (new regression) |
| Codex | 4 concurrent with a raised limit; 3 by default | Timing correct. **Each completion prints twice** | Same as `main` |
| agy | **Blocked**: 402 before any subagent started | Not tested | Not tested |

## Builds and versions

| | |
|---|---|
| `main` | `bb5b851f57afb63d28fde4dd27ea950a400515a9` (debug build) |
| Fix | `9fbdd2d6c9f0aa0465ab054a3ac65cb090d76c92`, branch `fix/tui-background-subagents`. No PR was open when tested |
| Claude | `claude-agent-acp` 0.120.1, Agent SDK 0.3.355, Claude Code 2.1.355, model `claude-sonnet-5-6` (the account default), started by `bunx @agentclientprotocol/claude-agent-acp@latest` |
| Codex | `codex-acp` 2.18.0, Codex 0.180.0, model `gpt-6.3-astra`, started by `bunx @agentclientprotocol/codex-acp@latest` |
| agy | 1.6.6, started by `agy acp --disable-telemetry` |

Launch: `nori --agent <claude-code|codex|gemini> --yolo --skip-trust-directory` in a throwaway folder, with a new `HOME` and `NORI_HOME` and ACP wire recording on ([run.sh](scripts/run.sh)). The clean environment matters: Nori session machines set `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS`, which was not passed on. Sign-ins: Claude OAuth token, ChatGPT login, organization Gemini API key.

## How to read the times

All times are seconds after the prompt was submitted. "Shell" is the child's own `sleep` command, from the harness's child transcript. "Result" is when the child's result reached Nori on the ACP wire. "✓ shown" comes from one screen sample per second, so it can read up to about 1 s late.

## Claude Code on `main`: fail

| Child | Shell | Result | `✓` shown | Time on the `✓` |
|---|---|---|---|---|
| ALPHA-110 | 5.8–115.9 | 116.9 | about 5 | 0:04 |
| BRAVO-60 | 5.9–65.9 | 66.8 | 5.1 | 0:02 |
| CHARLIE-30 | 5.8–35.8 | 36.6 | 5.1 | 0:02 |
| DELTA-10 | 5.7–15.8 | 16.7 | 5.1 | 0:01 |

ALPHA's `✓` had scrolled off before the first sample, so its time comes from the wire (4.8) and its label from scrollback.

- **The harness reports it correctly.** At 4.7 each `Agent` call returns `isAsync: true, status: "async_launched"`, then `status: "completed"`. That means "launched". Nori reads it as "finished".
- The rows vanish at about 5 s, and the raw launch text ("internal metadata — never quote…") prints under each `✓`.
- Each real result arrives later as a `SubagentHandback` call carrying the child's `parentToolUseId`. Nori prints it as an ordinary parent tool call, so nothing ties it to its child.
- The parent's own messages are also late. BRAVO's was sent at 67.6 and shown at 116.1.

![False checks at 5 s](screens/claude-main-2-false-checks-5s.png)
![Hand-back shown as a parent tool call](screens/claude-main-3-handback-17s.png)

Video, 6x speed: [claude-main-6x.mp4](screens/claude-main-6x.mp4)

## Claude Code on the fix branch: children pass, parent text fails

| Child | Shell | Result | `✓` shown | Time on the `✓` | Text under the `✓` |
|---|---|---|---|---|---|
| ALPHA-110 | 5.1–115.1 | 116.3 | 117.2 | 1:55 | its own result line |
| BRAVO-60 | 5.0–65.0 | 66.2 | 67.2 | 1:04 | its own result line |
| CHARLIE-30 | 5.0–35.0 | 36.1 | 36.2 | 0:33 | its own result line |
| DELTA-10 | 5.0–15.0 | 16.0 | 16.2 | 0:13 | its own result line |

Fixed: four live rows, one completion per child, correct order and owner, no launch text, no `SubagentHandback` cells.

**New regression: the parent's messages are held until the turn ends, then run together.**

| Parent message | Sent | Shown on fix | Delay on fix | Delay on `main` (same message) |
|---|---|---|---|---|
| "DELTA-10 has finished" | 16.7 | 118.2 | 101 s | 19 s |
| "CHARLIE-30 has finished" | 36.7 | 118.2 | 81 s | 30 s |
| "BRAVO-60 has finished" | 66.9 | 118.2 | 51 s | 48 s |

- The five messages have different `messageId`s but print as one paragraph: "…as it finishes.DELTA-10 has finished…CHARLIE-30.CHARLIE-30 has finished…".
- The `✓` cells land inside the parent's numbered list, between notes 2 and 3.
- **Likely cause, from the timing and not confirmed in a debugger:** the TUI holds the last unfinished line of streamed text until a newline or another cell flushes it. On `main` the raw `SubagentHandback` and shell cells did that by accident. The fix hides them.
- **Suggested fix:** finish the current parent message when `messageId` changes and before a completion cell is inserted. A regression test needs parent messages between hand-backs that do not end in a newline.

![Rows stay live](screens/claude-fix-1-four-live-14s.png)
![At 100 s, three parent messages are still missing](screens/claude-fix-2-parent-text-withheld-100s.png)
![At the end they appear run together](screens/claude-fix-3-final-glued.png)

Video, 6x speed: [claude-fix-6x.mp4](screens/claude-fix-6x.mp4)

## Codex: timing passes, completions print twice

The first run (`main-codex`) used default settings. Codex allows four agents including the parent, so only three children overlapped and DELTA-10 started after CHARLIE-30 finished. The second run (`main-codex-r2`) set `[agents] max_concurrent_threads_per_session = 6` in `config.toml`, and all four overlapped:

| Child | Shell | Result | `✓` shown | Time on the `✓` |
|---|---|---|---|---|
| ALPHA-110 | 7.6–117.7 | 119.1 | 119.2 | 1:55 |
| BRAVO-60 | 9.7–69.7 | 72.0 | 72.2 | 1:05 |
| CHARLIE-30 | 12.9–42.9 | 44.3 | 45.2 | 0:34 |
| DELTA-10 | 16.2–26.2 | 28.1 | 28.2 | 0:15 |

- Rows, order and times are correct. The parent's result messages appeared within about 1.5 s.
- **Duplicate:** after each `✓`, the TUI also prints a raw `Tool [completed]: Complete subagent …` cell. This happens on `main` and on the fix branch.
- **Cause, from the source and the wire:** the adapter sends `Complete subagent` as `in_progress`, then `completed`. `HarnessSubagentStrip::observe` hides the first event but does not remember the call ID, because the child is already finished. The second event then prints as an ordinary tool.
- `wait` calls also print as raw JSON.
- The adapter does not send the child's final text, so a Codex `✓` has no result under it. The text is correct in the child transcripts.
- Two parent messages also ran together once on `main`: "05:22:28 UTC.All four subagents…". That is the same missing `messageId` break as above.

![Duplicate completion cells](screens/codex-main-2-duplicate-completion-46s.png)

Video, 6x speed: [codex-main-6x.mp4](screens/codex-main-6x.mp4)

## agy: blocked

The TUI started and accepted the prompt, but Google returned `402 RESOURCE_EXHAUSTED: Your prepayment credits are depleted`. Outside the TUI, two other Gemini models failed the same way, also after refreshing credentials. A TUI retry on the fix branch failed too. No subagent started, so nothing here says how agy rows behave. Billing settings were not changed.

**To unblock:** add prepaid credit to the AI Studio project behind the organization's `GEMINI_API_KEY`, or sign a Google account in to Antigravity.

![agy 402](screens/agy-main-402.png)

## Limits

- One run per harness and build, plus the Codex default-limit run. Treat the results as examples, not rates.
- Both adapters kept the ACP prompt open until the last child reported, so no result arrived after the turn ended. Results after the end of a turn were not exercised.
- `--yolo` was on, so permission prompts from children were not exercised.

## Files

`runs/<run>/` has `correlation.json` (per-child times and final text), `parent-messages.json` (sent and shown times), `wire-subagents.jsonl` (tool calls only), `screen-scrollback.txt` and `session.cast.gz` (`gunzip`, then `asciinema play`). Blocked agy runs have no correlation files. Account, quota and local home paths were removed, and the files were scanned for credentials.
