#!/usr/bin/env python3
"""graft.py <target incremental_tests.rs> <source incremental_tests.rs> <old fn> <new fn>
Replace the old test function in target with the new test function (and its doc comment) from source."""
import sys,re
def span(text,name):
    i=text.index(f"fn {name}(")
    s=text.rfind("\n\n",0,i)+2          # start of doc comment + #[test]
    depth=0; j=text.index("{",i)
    for k in range(j,len(text)):
        depth+= {"{":1,"}":-1}.get(text[k],0)
        if depth==0: return s,k+1
t=open(sys.argv[1]).read(); src=open(sys.argv[2]).read()
a,b=span(t,sys.argv[3]); c,d=span(src,sys.argv[4])
open(sys.argv[1],"w").write(t[:a]+src[c:d]+t[b:])
