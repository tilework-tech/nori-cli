# Usage: python3 -I card_cast.py <capture.ansi> <cols> <out.cast> [title]
# Cuts the goodbye card out of a tmux ANSI capture into a one-frame asciicast.
import json, re, sys
src, cols, out = sys.argv[1], int(sys.argv[2]), sys.argv[3]
title = sys.argv[4] if len(sys.argv) > 4 else ""
strip = lambda s: re.sub(r"\x1b\[[0-9;:]*m", "", s)
lines = open(src, encoding="utf-8").read().rstrip("\n").split("\n")
plain = [strip(l) for l in lines]
start = max(i for i, l in enumerate(plain) if "session ended" in l)
while start > 0 and plain[start - 1].strip():
    start -= 1
end = max(i for i, l in enumerate(plain) if l.startswith("nori resume"))
body = ([f"\x1b[2m# {title}\x1b[0m", ""] if title else []) + lines[start:end + 1]
with open(out, "w", encoding="utf-8") as f:
    f.write(json.dumps({"version": 2, "width": cols, "height": len(body) + 1}) + "\n")
    f.write(json.dumps([0.0, "o", "\x1b[?25l" + "\r\n".join(body) + "\x1b[0m"]) + "\n")
    f.write(json.dumps([1.0, "o", ""]) + "\n")
