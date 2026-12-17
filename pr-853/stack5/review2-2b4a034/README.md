# #853 after review: word emphasis kept in terminal history

Head `2b4a034` (new commit on `fb26e1e`). Actual parent: #852 head `1d1c02a`.
Also captured: the reviewed head `fb26e1e`, to show the regression this commit fixes.

All data is synthetic: `kit/diff_agent.py` from `pr-852/stack5-independent/kit/` edits a synthetic `shop/shipping.py`.
Real `nori` (release, debug assertions) ran in tmux at 100×34. Ghostty Web rendered the PNGs from `tmux capture-pane -e`.
Colour mode comes from `COLORTERM`: `truecolor`, or unset with `TERM=xterm-256color` for 256 colours (`../../../pr-854/stack5/review2-b8a656f/kit/s853.sh`, 5th argument).

| Where | Parent `1d1c02a` | Reviewed `fb26e1e` | Head `2b4a034` |
|---|---|---|---|
| History, truecolor | ![](parent853-truecolor-noask/2-edit-cell.png) | ![](reviewed853-truecolor-noask/2-edit-cell.png) | ![](head853-truecolor-noask/2-edit-cell.png) |
| History, 256 colours | ![](parent853-256-noask/2-edit-cell.png) | ![](reviewed853-256-noask/2-edit-cell.png) | ![](head853-256-noask/2-edit-cell.png) |
| Approval overlay, truecolor | ![](parent853-truecolor-ask/1-approval.png) | ![](reviewed853-truecolor-ask/1-approval.png) | ![](head853-truecolor-ask/1-approval.png) |
| Approval overlay, 256 colours | ![](parent853-256-ask/1-approval.png) | ![](reviewed853-256-ask/1-approval.png) | ![](head853-256-ask/1-approval.png) |

Changed-word background sequences in the raw ANSI (`*.ansi`), added side (`48;2;44;110;66` truecolor, `48;5;28` 256):

| Capture | Parent | Reviewed | Head |
|---|---|---|---|
| History (Edited cell), truecolor | 0 | 0 | 5 |
| History (Edited cell), 256 | 0 | 0 | 5 |
| Approval overlay, truecolor | 0 | 10 | 10 |
| Approval overlay, 256 | 0 | 10 | 10 |

The five marks are `6`, `, express=False`, `* (2 if express else 1)`, `Parcel` and `to`.

## Cause and fix
History applied the line style over each span (`insert_history.rs` merge, and the same in `wrapping.rs` when history lines are wrapped), so a diff line's tint hid the stronger tint of its changed words. Both now put the span's own style on top of the line's, as the viewport draws it.

## Tests
- New `diff_render::tests::changed_words_keep_their_emphasis_in_terminal_history`: renders a diff through `insert_history_lines` into the vt100 backend and checks the changed cell's background in truecolor and 256 colours, plus bold-underline in 16 colours. It fails on `fb26e1e` and passes on `2b4a034`.
- No existing snapshot changed: nori-tui 2045 passed at `2b4a034`.
