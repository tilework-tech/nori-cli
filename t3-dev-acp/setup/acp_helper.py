"""ACP stdio helper for setup and cleanup only (seed a test session, list, resume+close). It is NOT the client under test."""
import json, os, subprocess, sys, threading, queue, time
T = os.environ["TEST_ROOT"]
env = {"HOME": f"{T}/home", "PATH": "/usr/bin:/bin", "NORI_CLOUD_TRANSPORT": "acp",
       "NORI_SESSIONS_URL": "https://dev.norisessions.com", "NORI_NO_ANALYTICS": "1"}
p = subprocess.Popen([f"{T}/bin/nori-handroll", "cloud-acp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                     stderr=subprocess.PIPE, env=env, text=True, bufsize=1)
q = queue.Queue()
threading.Thread(target=lambda: [q.put(l) for l in p.stdout], daemon=True).start()
nid = 0
def call(method, params, timeout=60):
    global nid; nid += 1; my = nid
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": my, "method": method, "params": params}) + "\n"); p.stdin.flush()
    end = time.time() + timeout
    while time.time() < end:
        try: msg = json.loads(q.get(timeout=max(0.1, end - time.time())))
        except queue.Empty: break
        if msg.get("id") == my: return msg
    return {"error": "timeout"}
init = call("initialize", {"protocolVersion": int(os.environ.get("PV", "1")), "clientCapabilities": {}, "clientInfo": {"name": "interop-probe", "version": "0"}})
cmd = sys.argv[1]
if cmd == "init":
    print(json.dumps(init, indent=1))
elif cmd == "list":
    print(json.dumps(call("session/list", {}), indent=1))
elif cmd == "list-cwd":
    print(json.dumps(call("session/list", {"cwd": f"{T}/ws/synthetic-garden"}), indent=1))
elif cmd in ("delete", "close"):
    for sid in sys.argv[2:]:
        print(sid[:8], json.dumps(call("session/" + cmd, {"sessionId": sid})))
if cmd == "resume-close":
    for sid in sys.argv[2:]:
        r = call("session/resume", {"sessionId": sid, "cwd": f"{T}/ws/synthetic-garden", "mcpServers": []}, timeout=90)
        print(sid[:8], "resume", json.dumps({k: (v if k != "result" else "ok") for k, v in r.items()}))
        print(sid[:8], "close", json.dumps(call("session/close", {"sessionId": sid}, timeout=60)))
if cmd == "new":
    r = call("session/new", {"cwd": f"{T}/ws/synthetic-garden", "mcpServers": []}, timeout=120)
    sid = r.get("result", {}).get("sessionId")
    if sid:
        with open(f"{T}/logs/created-ids.txt", "a") as fh: fh.write(sid + "\n")
    print("new", "ok" if sid else json.dumps(r)[:400])
if cmd == "seed":
    r = call("session/new", {"cwd": f"{T}/ws/synthetic-garden", "mcpServers": []}, timeout=120)
    sid = r.get("result", {}).get("sessionId")
    if sid:
        with open(f"{T}/logs/created-ids.txt", "a") as fh: fh.write(sid + "\n")
        pr = call("session/prompt", {"sessionId": sid, "prompt": [{"type": "text", "text": "Setup seed for a synthetic interop test. Without using tools, reply with exactly: SEED-OK"}]}, timeout=240)
        print("seed prompt", json.dumps(pr)[:300])
    else:
        print("seed new failed", json.dumps(r)[:300])
p.stdin.close(); p.wait(timeout=20)
