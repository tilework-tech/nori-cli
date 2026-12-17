#!/usr/bin/env python3
"""Count changed-word emphasis in tmux -e captures.
Emphasis = truecolor/256 emphasis background, or bold+underline (16-color)."""
import re, sys, pathlib
EMPH = {"48;2;44;110;66","48;2;128;46;38","48;2;172;238;187","48;2;255;193;186","48;5;28","48;5;88","48;5;157","48;5;217"}
def scan(path):
    s = pathlib.Path(path).read_text(errors="replace")
    bg=set(); bold=ul=False; hits=0; bu=0
    for m in re.finditer(r"\x1b\[([0-9;]*)m|([^\x1b]+)", s):
        if m.group(1) is not None:
            ps=m.group(1).split(";") if m.group(1) else ["0"]; i=0
            while i<len(ps):
                p=ps[i]
                if p in("0",""): bg=set(); bold=ul=False
                elif p=="1": bold=True
                elif p=="4": ul=True
                elif p=="22": bold=False
                elif p=="24": ul=False
                elif p=="49": bg=set()
                elif p=="48":
                    n=3 if ps[i+1]=="5" else 5
                    bg={";".join(ps[i:i+n])}; i+=n-1
                i+=1
        else:
            t=m.group(2).strip()
            if not t: continue
            if bg & EMPH: hits+=len(t)
            if bold and ul: bu+=len(t)
    return hits, bu
for p in sys.argv[1:]:
    h,b=scan(p); print(f"{p}\temph_bg_chars={h}\tbold_underline_chars={b}")
