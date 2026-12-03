# /// script
# requires-python = ">=3.10"
# dependencies = ["pyte==0.8.2", "pillow==11.3.0"]
# ///
"""Generates the README wordmark banners, assets/nori-wordmark-{dark,light}.png.

The letters are a capture of the CLI's own settled welcome wordmark: the
`onigiri` example in nori-rs/tui-components renders the resting first-launch
scene in truecolor at 120x40, and this script keeps only the `nori` strokes
and the i dot. Each terminal cell is drawn in JetBrains Mono at the font's
own cell size (600 x 1320 units), clipped to the cell the way a terminal
clips it. Behind the letters each cell gets a 24-bit background from a
gradient centred on the i dot.

Needs cargo (rust-toolchain.toml) and JetBrains Mono installed.
Run from the repository root: uv run assets/nori-wordmark.py
"""

import json
import math
import subprocess
import sys
from pathlib import Path

import pyte
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
FONT_SIZE = 40  # px per em; output is 2x for a ~560 px README display
UPM_CELL = (600, 1320)  # JetBrains Mono advance and ascent + descent
ASCENT = 1020
PAD = (4, 2)  # empty cells around the word, columns and rows
RADIUS = 24  # rounded image corners, px

THEMES = {
    # The dark terminal background the welcome is designed on, and its glow
    # ramp (nori-rs/tui-components/src/onigiri/color.rs).
    "dark": {
        "bg": (0x16, 0x18, 0x1C),
        "centre": (0x19, 0x36, 0x29),
        "ink": None,  # the renderer's own resting stroke colour
        "dot": None,
        "glow": True,  # the renderer's resting glow around the strokes
    },
    # A light terminal: strokes in the theme foreground, the brand green
    # darkened for white paper.
    "light": {
        "bg": (0xF6, 0xF7, 0xF9),
        "centre": (0xDD, 0xF0, 0xE3),
        "ink": (0x2B, 0x2F, 0x36),
        "dot": (0x2E, 0x9E, 0x4F),
        "glow": False,  # the glow ramp is built for a dark background
    },
}
BOX = set("│─╭╮╰╯╵╷╴╶")
DOT = set("█▀▄■▬")


def capture() -> pyte.Screen:
    cast = ROOT / "target-wordmark.cast"
    subprocess.run(
        [
            "cargo", "run", "--quiet", "--release", "-p", "nori-tui-components",
            "--example", "onigiri", "--", "--cast", str(cast), "--size", "120x40",
            "--static", "--tier", "true", "--at", "6000",
        ],
        cwd=ROOT / "nori-rs",
        check=True,
    )
    lines = cast.read_text().splitlines()
    cast.unlink()
    head = json.loads(lines[0])
    screen = pyte.Screen(head["width"], head["height"])
    stream = pyte.ByteStream(screen)
    for line in lines[1:]:
        stream.feed(json.loads(line)[2].encode())
    return screen


def hex_rgb(value: str, default):
    return default if value == "default" else tuple(int(value[i : i + 2], 16) for i in (0, 2, 4))


def word_cells(screen: pyte.Screen):
    """The wordmark's cells, without the ball beside it or the caption below."""
    rows = range(screen.lines)
    cols = range(screen.columns)
    strokes = [(x, y) for y in rows for x in cols if screen.buffer[y][x].data in BOX]
    x0, x1 = min(x for x, _ in strokes), max(x for x, _ in strokes)
    y0, y1 = min(y for _, y in strokes), max(y for _, y in strokes)
    dots = [(x, y) for y in range(y0 - 3, y0) for x in range(x0, x1 + 3) if screen.buffer[y][x].data in DOT]
    assert dots, "the i dot is missing from the settled frame"
    top = min(y for _, y in dots)
    right = max(x1, max(x for x, _ in dots))
    box = (x0 - PAD[0], top - PAD[1], right + PAD[0], y1 + PAD[1])
    cells = {}
    for y in range(box[1], box[3] + 1):
        for x in range(box[0], box[2] + 1):
            c = screen.buffer[y][x]
            keep = (x0 <= x <= x1 and y0 <= y <= y1 and c.data in BOX) or (x, y) in dots
            data = c.data if keep else " "
            cells[(x - box[0], y - box[1])] = (data, c.fg, c.bg)
    dot_x = sum(x for x, _ in dots) / len(dots) - box[0] + 0.5
    dot_y = top - box[1] + 0.5
    size = (box[2] - box[0] + 1, box[3] - box[1] + 1)
    return cells, size, (dot_x, dot_y)


def render(cells, size, dot, theme) -> Image.Image:
    font_path = subprocess.run(
        ["fc-match", "-f", "%{file}", "JetBrains Mono:style=Regular"],
        capture_output=True, text=True, check=True,
    ).stdout
    assert "JetBrainsMono" in font_path, f"JetBrains Mono not installed: {font_path}"
    font = ImageFont.truetype(font_path, FONT_SIZE)
    cw = UPM_CELL[0] * FONT_SIZE / 1000
    ch = UPM_CELL[1] * FONT_SIZE / 1000
    W, H = round(size[0] * cw), round(size[1] * ch)
    img = Image.new("RGB", (W, H))
    draw = ImageDraw.Draw(img)
    # Gradient radius: the dot to the far lower-left corner of the word.
    reach = math.hypot(dot[0] * cw, (size[1] - dot[1]) * ch) * 0.85
    base = THEMES["dark"]["bg"]
    for (x, y), (data, fg, bg) in cells.items():
        d = math.hypot((x + 0.5 - dot[0]) * cw, (y + 0.5 - dot[1]) * ch) / reach
        t = max(0.0, 1.0 - d) ** 1.6
        col = [a + (b - a) * t for a, b in zip(theme["bg"], theme["centre"])]
        # The renderer's resting glow, added as a shift from its own base.
        glow = hex_rgb(bg, base) if theme["glow"] else base
        col = tuple(round(min(255, max(0, c + g - b0))) for c, g, b0 in zip(col, glow, base))
        box = (round(x * cw), round(y * ch), round((x + 1) * cw) - 1, round((y + 1) * ch) - 1)
        draw.rectangle(box, fill=col)
    for (x, y), (data, fg, _) in cells.items():
        if data == " ":
            continue
        colour = hex_rgb(fg, (255, 255, 255))
        if data in DOT and theme["dot"]:
            colour = theme["dot"]
        elif data in BOX and theme["ink"]:
            colour = theme["ink"]
        left, top = round(x * cw), round(y * ch)
        right, bottom = round((x + 1) * cw), round((y + 1) * ch)
        tile = img.crop((left, top, right, bottom))
        # Draw the glyph on its baseline and clip it to the cell.
        layer = Image.new("RGBA", (right - left, bottom - top), (0, 0, 0, 0))
        ImageDraw.Draw(layer).text((0, ASCENT * FONT_SIZE / 1000), data, font=font, fill=colour, anchor="ls")
        tile.paste(layer, (0, 0), layer)
        img.paste(tile, (left, top))
    mask = Image.new("L", img.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, W - 1, H - 1), RADIUS, fill=255)
    out = img.convert("RGBA")
    out.putalpha(mask)
    return out


def main() -> None:
    cells, size, dot = word_cells(capture())
    for name, theme in THEMES.items():
        path = ROOT / "assets" / f"nori-wordmark-{name}.png"
        render(cells, size, dot, theme).save(path, optimize=True)
        print(path.relative_to(ROOT), size, file=sys.stderr)


if __name__ == "__main__":
    main()
