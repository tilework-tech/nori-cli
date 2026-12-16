"""Check every frame of the README GIF.

- Each composer row (rows whose first cell has the composer fill) is filled
  from the left edge of column 0 to the right edge of column 79, with no
  terminal-background pixel anywhere in that span.
- The right padding never carries the fill (no step past column 79).
- The prompt glyph stays inside its two cells.
"""

import sys

from PIL import Image

BG, FILL = (23, 27, 33), (46, 49, 55)
gif = sys.argv[1]
cols = int(sys.argv[2]) if len(sys.argv) > 2 else 80
im = Image.open(gif)
w, h = im.size
pad = None
problems = []
composer_rows_seen = 0
for i in range(im.n_frames):
    im.seek(i)
    f = im.convert("RGB")
    px = f.load()
    if pad is None:
        cell = w / (cols + 2)  # agg pads one cell on each side
        pad = round(cell)
    left, right = pad, pad + round(cell * cols)
    for y in range(h):
        if px[left + 1, y] != FILL:
            continue
        composer_rows_seen += 1
        span = [px[x, y] for x in range(left, right)]
        if BG in span:
            problems.append((i, y, "background pixel inside composer row", span.index(BG) + left))
        tail = [px[x, y] for x in range(right, w)]
        if any(p != BG for p in tail):
            problems.append((i, y, "fill or glyph past the right edge", right))
        glyph = [x for x in range(left, right) if px[x, y] != FILL]
        prompt = [x for x in glyph if x < left + 2 * cell]
        if prompt and max(prompt) >= left + 2 * cell:
            problems.append((i, y, "prompt glyph wider than two cells", max(prompt)))
print(f"frames={im.n_frames} size={w}x{h} pad={pad} cell={cell:.2f} composer_rows={composer_rows_seen}")
for p in problems[:20]:
    print("PROBLEM", p)
print("OK" if not problems else f"{len(problems)} problems")
sys.exit(1 if problems else 0)
