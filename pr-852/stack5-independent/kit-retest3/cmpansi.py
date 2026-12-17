#!/usr/bin/env python3
"""Compare styled answer rows (SGR kept) of a streamed scrollback with the one-chunk reference.
usage: cmpansi.py <streamed 3-scrollback.ansi> <reference 3-scrollback.ansi> [--show]
Prints how many answer rows differ in text or style, and which probe each belongs to."""
import sys, re, difflib
SGR=re.compile(r"\x1b\[[0-9;:]*m")
def norm(l):
    # canonical per-character style: list of (char, active SGR params)
    out=[]; cur=""
    for tok in re.split(r"(\x1b\[[0-9;:]*m)", l):
        if SGR.fullmatch(tok or ""):
            p=tok[2:-1]
            if p in ("","0"): cur=""
            else:
                ps=[x for x in (cur+";"+p).split(";") if x and x not in ("39","49")]
                cur=";".join(sorted(set(ps)))
        else:
            out += [c+"\u0001"+cur for c in tok]
    s="".join(out).rstrip()
    return s
def plain(l): return SGR.sub("",l)
def answer(p):
    ls=open(p,errors="replace").read().split("\n")
    s=next(i for i,l in enumerate(ls) if "notes please" in plain(l))+1
    e=max(i for i,l in enumerate(ls) if plain(l).strip().endswith("Done."))
    return [l for l in ls[s:e+1] if plain(l).strip()]
a,b=answer(sys.argv[1]),answer(sys.argv[2])
na,nb=[norm(x) for x in a],[norm(x) for x in b]
d=[l for l in difflib.unified_diff(nb,na,lineterm="",n=0) if l[:1] in "+-" and not l.startswith(("+++","---"))]
print(len(d))
if "--show" in sys.argv:
    for l in d:
        chars=l[1:].split("\u0001")
        txt="".join(c[-1:] if i else c for i,c in enumerate(chars[:-1])) if False else None
        cells=re.findall(r"(.)\u0001([^\u0001]*?)(?=.\u0001|$)", l[1:])
        styles=sorted({s for _,s in cells if s})
        print(l[0], "".join(c for c,_ in cells).rstrip(), " styles:", styles)
