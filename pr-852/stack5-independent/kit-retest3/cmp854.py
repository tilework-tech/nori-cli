#!/usr/bin/env python3
"""Compare the answer region of a streamed scrollback with the one-chunk reference.
usage: cmp854.py <streamed 3-scrollback.txt> <reference 3-scrollback.txt> [--show]
Prints the number of answer lines that differ (unified diff +/- lines)."""
import sys, difflib
def answer(p):
    ls=[l.rstrip() for l in open(p, errors="replace")]
    s=next(i for i,l in enumerate(ls) if "notes please" in l)+1
    e=max(i for i,l in enumerate(ls) if l.strip().endswith("Done."))
    return [l for l in ls[s:e+1] if l.strip()]
a,b=answer(sys.argv[1]),answer(sys.argv[2])
d=[l for l in difflib.unified_diff(b,a,"reference","streamed",lineterm="",n=0) if l[:1] in "+-" and not l.startswith(("+++","---"))]
print(len(d))
if "--show" in sys.argv: print("\n".join(d))
