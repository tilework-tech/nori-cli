"""A synthetic ACP agent for goodbye-card proof.

Each prompt replays OpenCode-shaped tool lifecycles with made-up data: four
web searches with distinct queries, six fetches, one shell command, and three
delegated tasks (two of one subagent type, one of another), plus one tool whose
arguments carry an unrelated nested agent_type. Nothing here is real session
data.
"""
import json
import sys

def send(message):
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()

def update(session_id, payload):
    send({"jsonrpc": "2.0", "method": "session/update",
          "params": {"sessionId": session_id, "update": payload}})

def tool(session_id, call_id, title, kind, raw_input, lifecycle):
    update(session_id, {"sessionUpdate": "tool_call", "toolCallId": call_id,
                        "title": lifecycle[0] if lifecycle else title, "kind": kind,
                        "status": "pending", "rawInput": {}})
    update(session_id, {"sessionUpdate": "tool_call_update", "toolCallId": call_id,
                        "status": "in_progress", "rawInput": raw_input})
    for step in lifecycle[1:]:
        update(session_id, {"sessionUpdate": "tool_call_update", "toolCallId": call_id,
                            "status": "in_progress", "title": step})
    update(session_id, {"sessionUpdate": "tool_call_update", "toolCallId": call_id,
                        "status": "completed", "title": title,
                        "content": [{"type": "content", "content": {"type": "text", "text": "synthetic output"}}],
                        "rawOutput": {"output": "synthetic output", "metadata": {"truncated": False}}})

QUERIES = [
    '"Example Widget" release notes autumn',
    '"example-widget" maintainer who built it "Sample Org"',
    'Sample Org "Example Widget" origin story 2031',
    'site:example.test "free" plans "fastest" OR benchmark',
]

def weather(session_id, turn):
    for index, (title, raw_input) in enumerate([
        ("Weather Report", {"format": "Report"}),
        ("Weather Report", {"format": "Report"}),
        ("Weather Alert", {"level": "Alert"}),
    ]):
        tool(session_id, f"t{turn}-weather-{index}", title, "other", raw_input, [])
    update(session_id, {"sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "Synthetic research finished."}})

def replay(session_id, turn):
    if SCENARIO == "both":
        weather(session_id, turn + 100)
    for index, query in enumerate(QUERIES):
        tool(session_id, f"t{turn}-search-{index}", f"Parallel Web Search: {query}", "other",
             {"query": query, "numResults": 8},
             ["websearch", f'Parallel Web Search "{query}"'])
    for index in range(6):
        url = f"https://docs.example.test/page-{index}"
        tool(session_id, f"t{turn}-fetch-{index}", url, "fetch", {"url": url}, [])
    tool(session_id, f"t{turn}-shell", "printf ok", "execute", {"command": "printf ok"}, [])
    for index, (kind, description) in enumerate([
        ("explore", "Map the synthetic module"),
        ("general", "Draft the synthetic summary"),
        ("explore", "Map another synthetic module"),
    ]):
        tool(session_id, f"t{turn}-task-{index}", description, "think",
             {"description": description, "prompt": "synthetic prompt", "subagent_type": kind},
             ["task"])
    tool(session_id, f"t{turn}-issues", "issues_search", "other",
         {"filter": {"agent_type": "synthetic-queue", "state": "open"}}, [])
    update(session_id, {"sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "Synthetic research finished."}})

SCENARIO = sys.argv[1] if len(sys.argv) > 1 else "core"
turn = 0
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    message = json.loads(line)
    method = message.get("method")
    if "id" not in message or method is None:
        continue
    request_id = message["id"]
    if method == "initialize":
        result = {"protocolVersion": 1, "agentCapabilities": {"loadSession": False},
                  "authMethods": [], "agentInfo": {"name": "synthetic-agent", "version": "0.0.1"}}
    elif method == "session/new":
        result = {"sessionId": "synthetic-session-1"}
    elif method == "session/prompt":
        turn += 1
        if SCENARIO == "weather":
            weather(message["params"]["sessionId"], turn)
        else:
            replay(message["params"]["sessionId"], turn)
        result = {"stopReason": "end_turn"}
    else:
        send({"jsonrpc": "2.0", "id": request_id,
              "error": {"code": -32601, "message": f"method not found: {method}"}})
        continue
    send({"jsonrpc": "2.0", "id": request_id, "result": result})
