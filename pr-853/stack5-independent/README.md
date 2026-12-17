# #853 independent verification: word emphasis in diffs

**Verdict: changes needed.** Verified head `fb26e1e` against its parent `1d1c02a`.

All data is synthetic. `kit/diff_agent.py` (in `pr-852/stack5-independent/kit/`) is a small ACP agent configured through `[[agents]]`. It sends an edit tool call with a `diff` for a synthetic `shop/shipping.py`, optionally behind a permission request.
Real `nori` ran in tmux at 100×34 with truecolor.

| Where | Before (`1d1c02a`) | After (`fb26e1e`) |
|---|---|---|
| Approval overlay | ![](852-ask/1-approval.png) | ![](853-ask/1-approval.png) |
| Completed "Edited" cell in the transcript | ![](852-noask/2-edit-cell.png) | ![](853-noask/2-edit-cell.png) |

## Findings
1. **Works in the viewport.** In the approval overlay and the in-progress edit cell, `4→6`, `, express=False`, `* (2 if express else 1)`, `Order→Parcel` and `for→to` get the stronger tint. Context lines, line numbers and pure adds/deletes are unchanged.
2. **Lost in the transcript, which is the stated main use (agent edit cells).** Once the edit cell is written to terminal history, the changed words have no stronger tint (`853-noask/2-edit-cell.png`, `853-ask/2-edit-cell.png`). Raw ANSI for the `base = 6` line:
   - overlay: `…\e[48;2;44;110;66m6\e[39m\e[48;2;33;58;43m`, with the emphasis background
   - history: `…\e[38;2;250;179;135m6`, where the line's background stays in effect
   - Root cause: `tui/src/insert_history.rs:44` `merged_line_spans` uses `span.style.patch(line.style)`, so the diff line's `bg` replaces the emphasis span's `bg`. Ratatui's viewport path lets the span win.
   - The merge order predates this PR, but the PR's feature depends on it, so this counts as incomplete stated behavior.
   - Expected scope: truecolor and 256-color terminals. The 16-color bold-underline should survive, because modifiers add. I did not check that in a terminal.
3. The author's proof rendered `create_diff_summary` directly to ANSI, so it never went through the history writer.

## Tests and CI
- CI passed all 5 checks on `fb26e1e`.
- The new snapshot and unit tests cover `diff_render` output only, not the history writer.
- Full suites at final head `6d88e35` passed (counts in `pr-852/stack5-independent/README.md`).

Suggested regression test: insert a word-emphasized diff line through `insert_history_lines` into a vt100 backend, then assert the emphasis background on the changed cells.
