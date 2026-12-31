"""Hold an ACP prompt open until a guarded steer races its completion."""
import json
import sys
import threading
import time
from pathlib import Path

owner = None
sessions = 0
version = Path("version").read_text()
name = Path("name").read_text() if Path("name").exists() else "@agentclientprotocol/claude-agent-acp"
advertises_steering = not Path("no-steering").exists()


def delayed_response(request_id, result):
    while not Path("release").exists():
        time.sleep(0.01)
    respond(request_id, result)


def say(session_id, text):
    print(json.dumps({"jsonrpc": "2.0", "method": "session/update",
                      "params": {"sessionId": session_id, "update": {
                          "sessionUpdate": "agent_message_chunk",
                          "content": {"type": "text", "text": text}}}}), flush=True)


def respond(request_id, result):
    print(json.dumps({"jsonrpc": "2.0", "id": request_id, "result": result}), flush=True)


def observed(kind, text):
    with open("observed", "a", encoding="utf-8") as log:
        print(kind, text, file=log)


for line in sys.stdin:
    frame = json.loads(line)
    method = frame.get("method")
    params = frame.get("params", {})
    if not method and frame.get("id") == "permission":
        observed("decision", frame["result"]["outcome"]["outcome"])
    elif method == "initialize":
        respond(frame["id"], {
            "protocolVersion": 1,
            "agentCapabilities": {"sessionCapabilities": {"close": {}}},
            "agentInfo": {"name": name, "version": version},
            "_meta": {"steering": {"supported": advertises_steering}},
        })
    elif method == "session/new":
        sessions += 1
        respond(frame["id"], {"sessionId": "fixture" if sessions == 1 else f"fixture-{sessions}"})
    elif method == "session/prompt":
        text = params["prompt"][-1]["text"]
        observed("prompt", text)
        if text in ("original", "at boundary"):
            owner = frame["id"]
        elif text == "wait for release":
            threading.Thread(target=delayed_response,
                             args=(frame["id"], {"stopReason": "end_turn"}), daemon=True).start()
        else:
            # The reply every other prompt gets; compaction needs one to use
            # as its summary.
            if Path("reply").exists():
                say(params["sessionId"], Path("reply").read_text())
            respond(frame["id"], {"stopReason": "end_turn"})
    elif method == "session/close":
        print(json.dumps({"jsonrpc": "2.0", "id": owner,
                          "error": {"code": -32603, "message": "Stopped to close"}}), flush=True)
        respond(frame["id"], {})
    elif method == "_session/steering":
        assert params["sessionId"] == "fixture"
        assert params["_meta"]["steering"]["idleBehavior"] == "promptRequired"
        text = params["prompt"][-1]["text"]
        observed("steer", text)
        if text == "at boundary":
            print(json.dumps({"jsonrpc": "2.0", "id": "permission", "method": "session/request_permission",
                              "params": {"sessionId": "fixture", "toolCall": {"toolCallId": "synthetic-write"},
                                         "options": [{"optionId": "deny", "name": "Deny", "kind": "reject_once"}]}}), flush=True)
            respond(owner, {"stopReason": "end_turn"})
            respond(frame["id"], {"outcome": "promptRequired", "reason": "noRunningTurn"})
        elif text in ("no receipt", "late receipt"):
            respond(owner, {"stopReason": "end_turn"})
            if text == "late receipt":
                threading.Thread(target=delayed_response,
                                 args=(frame["id"], {"outcome": "injected"}), daemon=True).start()
        elif text == "stream early":
            print(json.dumps({"jsonrpc": "2.0", "method": "session/update",
                            "params": {"sessionId": "fixture", "update": {"sessionUpdate": "agent_message_chunk",
                                      "content": {"type":"text", "text":"agent observed correction"}}}}), flush=True)
            time.sleep(0.05)
            respond(frame["id"], {"outcome": "injected"})
        elif text == "refuse":
            respond(frame["id"], {"outcome": "failed"})
        elif text == "unexpected result":
            respond(frame["id"], {})
        else:
            respond(frame["id"], {"outcome": "injected"})
    elif method and "id" in frame:
        print(json.dumps({"jsonrpc": "2.0", "id": frame["id"],
                          "error": {"code": -32601, "message": "Method not found"}}), flush=True)
