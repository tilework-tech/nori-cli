#!/usr/bin/env python3
"""Synthetic ACP agent that advertises model and thought-level options and
refuses every change with a scripted JSON-RPC error. All content synthetic.
REFUSE_MODEL / REFUSE_EFFORT: JSON error objects; unset accepts the change."""
import json, os, sys

def opts(model, level):
    return [
        {"id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": model,
         "options": [{"value": "orbit-standard", "name": "Orbit Standard"}, {"value": "orbit-swift", "name": "Orbit Swift"}]},
        {"id": "thought_level", "name": "Thought Level", "category": "thought_level", "type": "select",
         "currentValue": level, "options": [{"value": "low", "name": "Low"}, {"value": "medium", "name": "Medium"}, {"value": "high", "name": "High"}]},
    ]
state = {}
def send(m): sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    try: m = json.loads(line)
    except Exception: continue
    if "method" not in m or m.get("id") is None: continue
    rid, meth, p = m["id"], m["method"], m.get("params") or {}
    if meth == "initialize":
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {}, "authMethods": [],
              "agentInfo": {"name": "orbit", "title": "Orbit Synthetic", "version": "0.0.1"}}})
    elif meth == "session/new":
        sid = "orbit-%d" % (len(state) + 1); state[sid] = ["orbit-standard", "medium"]
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": sid, "configOptions": opts(*state[sid])}})
    elif meth == "session/set_config_option":
        sid, cid, val = p.get("sessionId"), p.get("configId"), p.get("value")
        env = os.environ.get("REFUSE_MODEL" if cid == "model" else "REFUSE_EFFORT")
        if env:
            send({"jsonrpc": "2.0", "id": rid, "error": json.loads(env)})
        else:
            s = state.setdefault(sid, ["orbit-standard", "medium"])
            s[0 if cid == "model" else 1] = val
            send({"jsonrpc": "2.0", "id": rid, "result": {"configOptions": opts(*s)}})
    elif meth == "session/prompt":
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": p["sessionId"], "update": {
            "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Synthetic reply."}}}})
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
    else:
        send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32601, "message": "Method not found"}})
