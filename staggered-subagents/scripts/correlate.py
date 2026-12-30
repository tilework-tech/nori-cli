#!/usr/bin/env python3
"""Correlate harness transcripts, the ACP wire and the TUI screen for each child.
correlate.py <run> -> JSON on stdout. Times are seconds after the prompt was submitted."""
import json,sys,glob,re,datetime as d
r=sys.argv[1]; sub=float(open(f"runs/{r}/submitted").read())
iso=lambda s:d.datetime.fromisoformat(s.replace("Z","+00:00")).timestamp()
rd=lambda f:[json.loads(l) for l in open(f)]
wire=rd(glob.glob(f"runs/{r}/home/nori/acp-wire/*.jsonl")[0]); frames=rd(f"runs/{r}/frames.jsonl")
rel=lambda t:round(t-sub,1) if t else None
LAB={"alpha":"ALPHA-110","bravo":"BRAVO-60","charlie":"CHARLIE-30","delta":"DELTA-10"}
kids={v:{"label":v} for v in LAB.values()}
def lab(s):
    for k,v in LAB.items():
        if s and k in s.lower(): return v
LINE=re.compile(r"(\w+-\d+) start=(\d\d:\d\d:\d\d) end=(\d\d:\d\d:\d\d)")
# 1. harness transcripts
for f in glob.glob(f"runs/{r}/home/.claude/projects/*/*/subagents/*.jsonl"):
    m=json.load(open(f.replace(".jsonl",".meta.json"))); k=kids[m["description"]]; k["request"]=m.get("requestShape"); k["child_id"]=f.split("agent-")[-1][:-6]
    for o in rd(f):
        c=(o.get("message") or {}).get("content")
        for b in c if isinstance(c,list) else []:
            if b.get("type")=="tool_use" and b["name"]=="Bash": k["shell_start"]=rel(iso(o["timestamp"]))
            if b.get("type")=="tool_result" and LINE.search(str(b.get("content"))) and "shell_end" not in k: k["shell_end"]=rel(iso(o["timestamp"]))
            if b.get("type")=="tool_use" and b["name"]=="SubagentHandback": k["final_text"]=b["input"]["message"]; k["child_final"]=rel(iso(o["timestamp"]))
for f in glob.glob(f"runs/{r}/home/.codex/sessions/*/*/*/*.jsonl"):
    L=rd(f); m=L[0]["payload"]; src=json.dumps(m.get("source"))+str(m.get("agent_path")); l=lab(src)
    if not m.get("parent_thread_id") or not l: continue
    k=kids[l]; k["child_id"]=m["id"]; t0=iso(L[0]["timestamp"])
    for o in L:
        p=o["payload"]; t=iso(o["timestamp"])
        if t<=t0+0.005: continue
        ty=p.get("type"); s=json.dumps(p)
        if ty in("custom_tool_call","function_call","local_shell_call") and "sleep" in s: k.setdefault("shell_start",rel(t))
        if ty in("custom_tool_call_output","function_call_output") and LINE.search(s): k["shell_end"]=rel(t)
        if ty=="task_complete": k["final_text"]=p.get("last_agent_message"); k["child_final"]=rel(t)
# 2. wire
par={}
turn_end=None
for o in wire:
    t=o["ts_ms"]/1000; m=o.get("message") or {}; u=(m.get("params") or {}).get("update") or {}
    if t<sub: continue
    if (m.get("result") or {}).get("stopReason") and turn_end is None: turn_end=rel(t)
    i=u.get("toolCallId"); ri=u.get("rawInput") or {}; ri=ri if isinstance(ri,dict) else {}; cc=(u.get("_meta") or {}).get("claudeCode") or {}
    if cc.get("toolName")=="Agent":
        if u["sessionUpdate"]=="tool_call": par[i]=[None,rel(t)]
        if ri.get("description"): par[i][0]=ri["description"]; kids[par[i][0]].setdefault("wire_launch",par[i][1])
        if (cc.get("toolResponse") or {}).get("isAsync"): kids[par[i][0]]["wire_async_launched"]=rel(t)
        if u.get("status")=="completed": kids[par[i][0]]["wire_agent_call_completed"]=rel(t)
    if cc.get("toolName")=="SubagentHandback" and u.get("status")=="completed": kids[par[cc["parentToolUseId"]][0]]["wire_result"]=rel(t)
    if ri.get("activityKind") and u["sessionUpdate"]=="tool_call":
        k=kids[lab(ri["agentPath"])]; k["wire_launch" if ri["activityKind"]=="started" else "wire_result"]=rel(t)
# 3. screen
for l,k in kids.items():
    key=l if "claude" in r else l.lower().replace("-","_")
    for f in frames:
        t=rel(f["ts"])
        if t<0: continue
        for ln in f["text"].split("\n"):
            if key not in ln: continue
            if re.match(r"\s*[✓✕]",ln):
                k.setdefault("tui_done_at",t); k.setdefault("tui_done_text",ln.strip())
            elif re.search(r"\s\d+:\d\d(\s|$)",ln) and not re.match(r"\s*[└│▏]",ln) and "Ran" not in ln and "start=" not in ln:
                k.setdefault("tui_row_first",t); k["tui_row_last"]=t
    if "tui_done_at" not in k:
        for ln in open(f"runs/{r}/scrollback.txt"):
            if key in ln and re.match(r"\s*[✓✕]",ln): k["tui_done_text"]=ln.strip()+" (scrollback)"
K=[k for k in kids.values()]
st=[k["shell_start"] for k in K if "shell_start" in k]; en=[k["shell_end"] for k in K if "shell_end" in k]
ev=sorted([(x,1) for x in st]+[(x,-1) for x in en]); c=mx=0
for _,v in ev: c+=v; mx=max(mx,c)
print(json.dumps({"run":r,"submitted_utc":d.datetime.fromtimestamp(sub,d.timezone.utc).isoformat(timespec="milliseconds"),"parent_turn_end":turn_end,"max_concurrent_child_shells":mx,"children":K},indent=1,ensure_ascii=False))
