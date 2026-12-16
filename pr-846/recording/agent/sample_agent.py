"""A scripted ACP agent for the README recording.

It answers two prompts about the checkout it runs in. Every path and line
number it quotes is looked up in the real files at prompt time, so the answer
fails loudly instead of drifting if the code moves.
"""

import json
import os
import sys
import threading
import time

GO_FILE = os.environ.get("SAMPLE_GO_FILE", "")
lock = threading.Lock()


def send(msg):
    with lock:
        sys.stdout.write(json.dumps(msg) + "\n")
        sys.stdout.flush()


def update(session_id, body):
    send({"jsonrpc": "2.0", "method": "session/update",
          "params": {"sessionId": session_id, "update": body}})


def line_of(path, needle):
    with open(path, encoding="utf-8") as f:
        for number, text in enumerate(f, 1):
            if needle in text:
                return number
    raise SystemExit(f"{needle!r} not found in {path}")


def say(session_id, text):
    for word in text.split(" "):
        update(session_id, {"sessionUpdate": "agent_message_chunk",
                            "content": {"type": "text", "text": word + " "}})
        time.sleep(0.035)


def read(session_id, call_id, rel, line, hold):
    path = os.path.join(os.getcwd(), rel)
    update(session_id, {"sessionUpdate": "tool_call", "toolCallId": call_id,
                        "title": f"Read {rel}", "kind": "read",
                        "status": "in_progress",
                        "locations": [{"path": path, "line": line}],
                        "rawInput": {"path": path}})
    hold()
    update(session_id, {"sessionUpdate": "tool_call_update",
                        "toolCallId": call_id, "status": "completed"})


def wait_for_go():
    while GO_FILE and not os.path.exists(GO_FILE):
        time.sleep(0.05)


CARGO = "nori-rs/Cargo.toml"
LAUNCHER = "nori-cli/bin/nori.js"


def crate_count():
    import tomllib
    with open(CARGO, "rb") as f:
        return len(tomllib.load(f)["workspace"]["members"])


def turn(session_id, text):
    time.sleep(0.02)
    if "javascript" in text.lower():
        pick = line_of(LAUNCHER, 'const binaryPath = path.join(archRoot, "nori", noriBinaryName);')
        run = line_of(LAUNCHER, "const child = spawn(binaryPath, process.argv.slice(2), {")
        read(session_id, "read-launcher", LAUNCHER, pick, lambda: time.sleep(1.2))
        time.sleep(0.3)
        say(session_id,
            f"Mostly the npm package. `nori.js` picks the prebuilt binary for "
            f"your platform on line {pick} and runs it with your arguments on "
            f"line {run}.")
    else:
        members = line_of(CARGO, "members = [")
        read(session_id, "read-cargo", CARGO, members, wait_for_go)
        time.sleep(0.3)
        say(session_id,
            f"I'd rather not: it already is. `{CARGO}` is a workspace of "
            f"{crate_count()} Rust crates, including the `nori` binary you are "
            f"talking to. A rewrite would only cost you a working CLI.")


def handle(msg):
    method, rid = msg.get("method"), msg.get("id")
    params = msg.get("params") or {}
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": rid, "result": {
            "protocolVersion": 1,
            "agentCapabilities": {"loadSession": False,
                                  "promptCapabilities": {}},
            "authMethods": []}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": rid,
              "result": {"sessionId": "sample-1"}})
    elif method == "session/prompt":
        def run():
            text = " ".join(b.get("text", "") for b in params.get("prompt", []))
            turn(params["sessionId"], text)
            send({"jsonrpc": "2.0", "id": rid,
                  "result": {"stopReason": "end_turn"}})
        threading.Thread(target=run, daemon=True).start()
    elif rid is not None and method is not None:
        send({"jsonrpc": "2.0", "id": rid,
              "error": {"code": -32601, "message": f"{method} not supported"}})


for raw in sys.stdin:
    if raw.strip():
        handle(json.loads(raw))
