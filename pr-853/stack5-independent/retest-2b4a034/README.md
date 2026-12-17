# #853 independent retest: changed-word emphasis in history

**Verdict: pass.** Head `2b4a034`, parent `1d1c02a` (#852). The earlier finding (emphasis lost once the Edited cell goes to terminal history) is fixed.

All data is synthetic. `kit/diff_agent.py` (in `pr-852/stack5-independent/kit/`) sends an edit with a diff for a synthetic `shop/shipping.py`. Real `nori` ran in tmux 3.3a at 100×34. Scripts are in `pr-852/stack5-independent/kit-retest/` (`s853c.sh`, `s853matrix.sh`, `check853.py`).

Color depth is set through `TERM`/`COLORTERM`. The light runs set the tmux pane to `bg=#f0efeb`, and nori detected it as light (light tints in the raw ANSI). Light PNGs are rendered with those pane colors (`render-light.sh`).

## Where the changed words keep their emphasis

Counted from raw `tmux capture-pane -e` ANSI by `check853.py`: characters drawn with the emphasis background (truecolor/256) or bold underline (16 colors). History = the finished Edited cell written above the viewport. Scrollback = after a second turn pushes it further up (it then holds two edit cells).

| Terminal | Parent `1d1c02a` history | Reviewed `fb26e1e` history | Head `2b4a034` history | Head scrollback | Head approval popup |
|---|---|---|---|---|---|
| truecolor, dark | 0 | **0** | 50 | 100 | 100 |
| 256 colors, dark | 0 | **0** | 50 | 100 | 100 |
| 16 colors, dark (bold underline) | 0 | 50 | 50 | 100 | 100 |
| truecolor, light | 0 | **0** | 50 | 100 | 100 |
| 256 colors, light | 0 | **0** | 50 | 100 | 100 |
| 16 colors, light (bold underline) | 0 | 50 | 50 | 100 | 100 |

Raw counts: `emphasis-counts.tsv`. As predicted in the first review, 16 colors already worked on `fb26e1e` because modifiers add.

| | Reviewed `fb26e1e` | Head `2b4a034` |
|---|---|---|
| truecolor, dark, history | ![](captures/reviewed-fb26e1e-history-tc-dark/2-edit-cell.png) | ![](captures/head-2b4a034-history-tc-dark/2-edit-cell.png) |
| truecolor, light, history | ![](captures/reviewed-fb26e1e-history-tc-light/2-edit-cell.png) | ![](captures/head-2b4a034-history-tc-light/2-edit-cell.png) |
| 256 colors, dark, history | ![](captures/reviewed-fb26e1e-history-256-dark/2-edit-cell.png) | ![](captures/head-2b4a034-history-256-dark/2-edit-cell.png) |
| 16 colors, dark, history | ![](captures/reviewed-fb26e1e-history-16-dark/2-edit-cell.png) | ![](captures/head-2b4a034-history-16-dark/2-edit-cell.png) |
| Approval popup, truecolor dark (head) | | ![](captures/head-2b4a034-approval-tc-dark/1-approval.png) |

## No other history styling changed
`2b4a034` changes the history merge order for every line (the span's style now wins over the line's style, as in the viewport). Comparing the full scrollback ANSI of `fb26e1e` and `2b4a034` in all six modes:
- Plain text is identical.
- Only the 6 emphasized diff rows per edit cell differ, in truecolor and 256. 16 colors is byte-identical.
- The header, prompt, status line and agent message are unchanged.

## Preexisting, not this PR
On a light background, syntax colors on the diff tints are low-contrast (for example `base = 4`). The parent looks the same (`captures/parent-1d1c02a-history-tc-light/2-edit-cell.png`).

## Tests and CI
- CI: all 5 checks passed on `2b4a034`.
- `changed_words_keep_their_emphasis_in_terminal_history` fails when `insert_history.rs` and `wrapping.rs` are reverted to `fb26e1e`, and passes on the head (`kit-retest/tests-and-red.sh`).
- At the final head `fc96d84`: `cargo test -p nori-tui` passed 2063, and `tui-pty-e2e` passed 391 with 0 failures.
