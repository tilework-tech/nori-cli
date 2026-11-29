# Usage: python3 -I render_pane.py <capture.ansi> <popup.ansi> <width> <out.cast>
# Builds a one-frame asciicast of the sent prompt's echo row, the /status card
# and composer, and the /settings popup row from tmux ANSI captures.
import json, re, sys
src, popup, width, out = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
plain = lambda l: re.sub(r"\x1b\[[0-9;:]*m", "", l)
lines = open(src, encoding="utf-8").read().rstrip("\n").split("\n")
echo = next(i for i, l in enumerate(lines) if "run the synthetic research" in plain(l))
status = max(i for i, l in enumerate(lines) if plain(l).strip() == "/status")
tail = lines[status:]
while tail and not plain(tail[-1]).strip():
    tail.pop()
pop = [l for l in open(popup, encoding="utf-8").read().split("\n") if "/settings" in plain(l)]
gap = "\x1b[2m  ⋮\x1b[0m"
body = [lines[echo], gap, *tail, gap, *pop]
with open(out, "w", encoding="utf-8") as f:
    f.write(json.dumps({"version": 2, "width": width, "height": len(body) + 1}) + "\n")
    f.write(json.dumps([0.0, "o", "\x1b[?25l\x1b[0m" + "\r\n".join(body) + "\x1b[0m"]) + "\n")
    f.write(json.dumps([1.5, "o", "\x1b[0m"]) + "\n")
