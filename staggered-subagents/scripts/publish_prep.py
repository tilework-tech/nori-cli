#!/usr/bin/env python3
"""publish_prep.py <run> <outdir>: sanitized cast + filtered wire (subagent lifecycle only)."""
import json,sys,glob,os
r,o=sys.argv[1:]; os.makedirs(o,exist_ok=True); sub=float(open(f"runs/{r}/submitted").read())
home=os.path.expanduser("~")
def clean(s): return s.replace(f"{home}/org/workspace/.local/staggered/runs/{r}/home","/home/demo").replace(home,"/home/demo")
with open(f"runs/{r}/session.cast") as f, open(f"{o}/session.cast","w") as g:
    h=json.loads(f.readline()); h={k:h[k] for k in("version","width","height","timestamp")}; h["title"]=r; g.write(json.dumps(h)+"\n")
    for l in f: g.write(clean(l))
KEEP={"tool_call","tool_call_update"}
with open(f"{o}/wire-subagents.jsonl","w") as g:
    for l in open(glob.glob(f"runs/{r}/home/nori/acp-wire/*.jsonl")[0]):
        x=json.loads(l); m=x.get("message") or {}; t=round(x["ts_ms"]/1000-sub,3)
        u=(m.get("params") or {}).get("update") or {}
        if u.get("sessionUpdate") in KEEP: e={"t":t,"update":u}
        elif (m.get("result") or {}).get("agentInfo"): e={"t":t,"agentInfo":m["result"]["agentInfo"]}
        elif (m.get("result") or {}).get("stopReason"): e={"t":t,"promptResult":m["result"]["stopReason"]}
        elif m.get("method")=="session/prompt": e={"t":t,"clientSent":"session/prompt"}
        elif u.get("sessionUpdate")=="agent_message_chunk" and "error" in json.dumps(u): e={"t":t,"update":u}
        else: continue
        g.write(clean(json.dumps(e,ensure_ascii=False))+"\n")
