# Usage: python3 -I render.py <capture.ansi> <width> <out.cast>
# Wraps the card region of a tmux ANSI capture in a one-frame asciicast.
import json, re, sys
src, width, out = sys.argv[1], int(sys.argv[2]), sys.argv[3]
lines = open(src, encoding="utf-8").read().rstrip("\n").split("\n")
plain = [re.sub(r"\x1b\[[0-9;:]*m", "", l) for l in lines]
start = max(i for i, l in enumerate(plain) if "session ended" in l) - 1
end = max(i for i, l in enumerate(plain) if l.startswith("nori resume")) 
body = lines[start:end + 1]
while body and not re.sub(r"\x1b\[[0-9;:]*m", "", body[-1]).strip():
    body.pop()
with open(out, "w", encoding="utf-8") as f:
    f.write(json.dumps({"version": 2, "width": width, "height": len(body) + 1}) + "\n")
    f.write(json.dumps([0.0, "o", "\x1b[?25l\x1b[0m" + "\r\n".join(body) + "\x1b[0m"]) + "\n")
    f.write(json.dumps([1.5, "o", "\x1b[0m"]) + "\n")
