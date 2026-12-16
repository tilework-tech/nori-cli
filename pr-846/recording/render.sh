#!/bin/bash
# render.sh RAW_CAST OUT_GIF CUT_SECONDS HOLD_SECONDS
set -euo pipefail
R=$(cd "$(dirname "$0")" && pwd)
RAW=$1 OUT=$2 CUT=$3 HOLD=$4
TRIM=${OUT%.gif}.cast
"$R/venv/bin/python" -I - "$RAW" "$TRIM" "$CUT" "$HOLD" <<'EOF'
import json, re, sys
OSC = re.compile(r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)")
raw, dst, cut, hold = sys.argv[1], sys.argv[2], float(sys.argv[3]), float(sys.argv[4])
lines = open(raw, encoding="utf-8").read().splitlines()
kept = [lines[0]]
last = 0.0
pending, syncing = "", False
for line in lines[1:]:
    t, kind, data = json.loads(line)
    if t >= cut:
        break
    data = OSC.sub("", data)
    # Hold output inside a synchronized update (?2026h ... ?2026l) until it
    # ends, as a terminal that supports the mode would.
    out = ""
    for part in re.split(r"(\x1b\[\?2026[hl])", data):
        if part == "\x1b[?2026h":
            syncing = True
            pending += part
        elif part == "\x1b[?2026l":
            syncing = False
            out += pending + part
            pending = ""
        elif syncing:
            pending += part
        else:
            out += part
    if out:
        kept.append(json.dumps([t, kind, out]))
        last = t
kept.append(json.dumps([last + hold, "o", ""]))
open(dst, "w", encoding="utf-8").write("\n".join(kept) + "\n")
EOF
THEME=171b21,e1e8ee,171b21,ec7a7a,9bd65f,e6c56d,7fb0f0,c79bf0,8bd6e2,e1e8ee,666b72,f29595,b2e37f,f0d58e,9cc3f5,d6b3f5,a6e3ec,ffffff
"$R/bin/agg" --font-dir "$R/fonts" \
  --font-family "JetBrains Mono,Noto Sans Mono CJK JP,DejaVu Sans Mono" \
  --font-size "${FONT_SIZE:-20}" --theme "$THEME" --idle-time-limit 5 \
  --fps-cap "${FPS:-30}" --last-frame-duration "${HOLD_LAST:-4}" "$TRIM" "$OUT"
echo "$OUT"
