#!/usr/bin/env python3
"""parent.py <run>: for each parent message, when it was sent on the wire and first seen on screen."""
import json,sys,glob,re
r=sys.argv[1]; sub=float(open(f"runs/{r}/submitted").read()); M={}; order=[]
for l in open(glob.glob(f"runs/{r}/home/nori/acp-wire/*.jsonl")[0]):
    o=json.loads(l); u=((o.get("message") or {}).get("params") or {}).get("update") or {}
    if u.get("sessionUpdate")!="agent_message_chunk" or ((u.get("_meta") or {}).get("claudeCode") or {}).get("parentToolUseId"): continue
    t=o["ts_ms"]/1000-sub; k=u.get("messageId")
    if t<0: continue
    if k not in M: M[k]={"first":t,"text":""}; order.append(k)
    M[k]["last"]=t; M[k]["text"]+=u["content"].get("text","")
F=[(f["ts"]-sub,re.sub(r"\s+","",f["text"])) for f in map(json.loads,open(f"runs/{r}/frames.jsonl")) if f["ts"]>sub]
end=re.sub(r"\s+","",open(f"runs/{r}/scrollback.txt").read()); out=[]; prev=None
for k in order:
    m=M[k]; txt=m["text"].strip()
    paras=[p for p in txt.split("\n") if p.strip() and "|" not in p]
    def seen(p):
        n=re.sub(r"[*`_]|\s+","",p)[:28]; return next((round(t,1) for t,s in F if n in s),None)
    glued=bool(prev) and (re.sub(r"[*`_]|\s+","",prev)[-12:]+re.sub(r"[*`_]|\s+","",txt)[:12]) in end
    sc=open(f"runs/{r}/scrollback.txt").read(); j=re.sub(r"\s*\n\s*","",sc)
    out.append({"messageId":k,"sent_first":round(m["first"],1),"sent_last":round(m["last"],1),"first_paragraph":paras[0][:70] if paras else "","first_paragraph_seen":seen(paras[0]) if paras else None,"last_paragraph":paras[-1][:70] if paras else "","last_paragraph_seen":seen(paras[-1]) if paras else None}); prev=txt
print(json.dumps(out,indent=1,ensure_ascii=False))
