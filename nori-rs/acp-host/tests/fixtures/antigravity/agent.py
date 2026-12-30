"""A scripted `agy`: answers each prompt with the next turn in $TURNS, and
records steps in the conversation database where `agy` keeps it.

A turn is a list of actions:
  {"say": text}                 send a message chunk
  {"answer": text}              the same, recorded as a model response
  {"fail": {...}, "say": text}  record an error step, then send its chunk
  {"stop": reason}              end with this stop reason, not end_turn
"""

import json
import os
import sqlite3
import sys

USER, MODEL, ERROR = 14, 15, 17
turns = iter(json.loads(os.environ["TURNS"]))
store = os.path.join(os.environ["HOME"], ".gemini/antigravity-cli/conversations")
os.makedirs(store, exist_ok=True)


def varint(value):
    out = b""
    while value > 127:
        out += bytes([value & 127 | 128])
        value >>= 7
    return out + bytes([value])


def field(number, value):
    if isinstance(value, int):
        return varint(number << 3) + varint(value)
    value = value.encode() if isinstance(value, str) else value
    return varint(number << 3 | 2) + varint(len(value)) + value


def error_step(error):
    if "captured" in error:
        with open(error["captured"], "rb") as captured:
            return captured.read()
    details = b"".join(
        field(number, error[name])
        for number, name in [(2, "short_error"), (5, "body"), (7, "code"), (10, "info")]
        if name in error
    )
    return field(1, ERROR) + field(24, field(3, details))


db = None


def record(kind, payload=b""):
    global db
    if os.environ.get("NO_DATABASE"):
        return
    if db is None:
        db = sqlite3.connect(os.path.join(store, "s1.db"), isolation_level=None)
        db.execute("pragma journal_mode=wal")
        db.execute("create table steps (idx integer primary key, step_type integer, step_payload blob)")
    db.execute("insert into steps (step_type, step_payload) values (?, ?)", (kind, payload))


def send(frame):
    print(json.dumps({"jsonrpc": "2.0", **frame}), flush=True)


def update(**fields):
    send({"method": "session/update", "params": {"sessionId": "s1", "update": fields}})


for raw in sys.stdin:
    message = json.loads(raw)
    method = message.get("method")
    if method == "initialize":
        send({"id": message["id"], "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif method == "session/new":
        category = "mode" if os.environ.get("NO_MODELS") else "model"
        option = {"id": category, "name": category, "category": category, "type": "select",
                  "currentValue": "a", "options": [{"value": "a", "name": "A"}]}
        send({"id": message["id"], "result": {"sessionId": "s1", "configOptions": [option]}})
    elif method == "session/prompt":
        record(USER)
        reason = "end_turn"
        for action in next(turns):
            if "fail" in action:
                record(ERROR, error_step(action["fail"]))
            if "answer" in action:
                record(MODEL)
            reason = action.get("stop", reason)
            text = action.get("say") or action.get("answer")
            if text:
                update(sessionUpdate="agent_message_chunk", content={"type": "text", "text": text})
                update(sessionUpdate="usage_update", used=0, size=1000000)
        send({"id": message["id"], "result": {"stopReason": reason}})
