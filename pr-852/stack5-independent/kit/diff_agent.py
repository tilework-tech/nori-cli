#!/usr/bin/env python3
"""Synthetic ACP agent: each prompt asks permission for an edit with a diff,
then reports the edit as a completed tool call. All content is synthetic."""
import json, os, sys, threading

OLD = """def shipping_cost(weight_kg, zone):
    base = 4
    rate = rates_for(zone)
    return base + weight_kg * rate

def label(order):
    return f"Order {order.id} for {order.city}"
"""
NEW = """def shipping_cost(weight_kg, zone, express=False):
    base = 6
    rate = rates_for(zone)
    return base + weight_kg * rate * (2 if express else 1)

def label(order):
    return f"Parcel {order.id} to {order.city}"
"""
lock = threading.Lock()
pending = {}
next_id = [1000]

def send(msg):
    with lock:
        sys.stdout.write(json.dumps(msg) + "\n"); sys.stdout.flush()

def request(method, params):
    next_id[0] += 1
    rid = next_id[0]
    ev = threading.Event(); pending[rid] = [ev, None]
    send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
    ev.wait(120)
    return pending.pop(rid)[1]

def update(sid, u):
    send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": u}})

cwds = {}
def handle_prompt(rid, p):
    sid = p["sessionId"]
    path = os.path.join(cwds.get(sid, os.getcwd()), "shop", "shipping.py")
    diff = {"type": "diff", "path": path, "oldText": OLD, "newText": NEW}
    tc = {"toolCallId": "edit-1", "title": "Edit shop/shipping.py", "kind": "edit",
          "status": "pending", "content": [diff], "locations": [{"path": path}],
          "rawInput": {"file_path": path, "old_string": OLD, "new_string": NEW}}
    update(sid, dict(tc, sessionUpdate="tool_call"))
    if os.environ.get("DIFF_AGENT_ASK"):
        request("session/request_permission", {"sessionId": sid, "toolCall": tc, "options": [
            {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
            {"optionId": "reject", "name": "Reject", "kind": "reject_once"}]})
    update(sid, {"sessionUpdate": "tool_call_update", "toolCallId": "edit-1", "status": "completed",
                 "content": [diff]})
    update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Updated the synthetic shipping helper."}})
    send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})

for line in sys.stdin:
    try: m = json.loads(line)
    except Exception: continue
    if "method" not in m:
        if m.get("id") in pending:
            pending[m["id"]][1] = m.get("result"); pending[m["id"]][0].set()
        continue
    meth, rid, p = m["method"], m.get("id"), m.get("params") or {}
    if rid is None: continue
    if meth == "initialize":
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {}, "authMethods": []}})
    elif meth == "session/new":
        sid = "synthetic-%d" % (len(cwds) + 1); cwds[sid] = p.get("cwd", os.getcwd())
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": sid}})
    elif meth == "session/prompt":
        threading.Thread(target=handle_prompt, args=(rid, p), daemon=True).start()
    else:
        send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32601, "message": "Method not found"}})
