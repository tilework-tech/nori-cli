# Verification of #846 at 738362a0

Served GIF: the README `src` (pinned `e9e95fac`) and `assets/nori-chat.gif` at `738362a0` are byte-identical (sha256 `7353336e…`).

## Verdict: one blocking defect

The final answer appears in the last frame, which shows for **0.6 s** before the loop restarts at an empty startup screen. The answer to the queued question can't be read. The previous README GIF held its final frame for 4.2 s.

![Ending frames](ending.png)

Top row: first answer appears (14.87 s), last spinner frame (17.23 s), final answer (17.30 s, shown for 0.6 s). Bottom row: loop restart (0 s).

```mermaid
gantt
  dateFormat X
  axisFormat %s
  section GIF (17.9 s)
  Startup hold         :0, 2
  Type Rust request    :2, 6
  Turn 1, queue typed  :6, 15
  Answer 1 visible     :15, 18
  Answer 2 visible 0.6 s :crit, 17, 18
```

## Passes
- nori-cli checkout (`~/nori-cli`), 80×22 grid (984×644 px, 12 px cells), 20 px type (old was 50 columns at about 14.5 px per cell)
- Rust request with pushback, `JavaScript` follow-up queued during the turn and sent next
- Facts match `main` at `09512e25`: 36 workspace members, `members` on line 2, `binaryPath` on line 29 and `spawn` on line 115 of `nori-cli/bin/nori.js`, `[[bin]] name = "nori"`
- Composer rows filled from x=12 to x=971 with no terminal background on all 193 frames (28,896 pixel rows, `composer-fill-check.js`)
- One global colour table, loops forever

## Tradeoff (not blocking, Cliff decides)
Cell width is about 4.4 px on a 390 px phone and 3.5 px at 320 px, compared with about 7 px in the old GIF. The text isn't readable without zooming. On desktop at 1440 px a cell is about 10 px.
