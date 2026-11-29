"""Independent synthetic ACP agent for verifying nori-cli #822.

Every prompt replays one scenario, chosen by the V822_SCENARIO environment
variable. All titles, queries, URLs and subagent types are made up.
"""
import json
import os
import sys

SCENARIO = os.environ.get("V822_SCENARIO", "core")


def send(message):
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


def up(sid, payload):
    send({"jsonrpc": "2.0", "method": "session/update",
          "params": {"sessionId": sid, "update": payload}})


def start(sid, cid, title, kind, raw=None, status="pending"):
    p = {"sessionUpdate": "tool_call", "toolCallId": cid, "title": title,
         "kind": kind, "status": status}
    if raw is not None:
        p["rawInput"] = raw
    up(sid, p)


def upd(sid, cid, **fields):
    p = {"sessionUpdate": "tool_call_update", "toolCallId": cid}
    for key, value in fields.items():
        p[{"raw": "rawInput"}.get(key, key)] = value
    up(sid, p)


def done(sid, cid, title=None, raw=None, status="completed"):
    f = {"status": status,
         "content": [{"type": "content", "content": {"type": "text", "text": "synthetic output"}}]}
    if title is not None:
        f["title"] = title
    if raw is not None:
        f["raw"] = raw
    upd(sid, cid, **f)


def opencode_search(sid, cid, query, final_title=None):
    """OpenCode-shaped: tool id title, empty input, then input, then argument title."""
    start(sid, cid, "websearch", "other", {})
    upd(sid, cid, status="in_progress", raw={"query": query, "numResults": 5})
    done(sid, cid, final_title or f"Parallel Web Search: {query}")


def subagent(sid, cid, title, kind, raw):
    start(sid, cid, title, kind, {})
    upd(sid, cid, status="in_progress", raw=raw)
    done(sid, cid)


def core(sid, t):
    for i, q in enumerate(["synthetic widget pricing", "Example Org roadmap 2031",
                           "zeta library benchmarks", "sample search tips"]):
        opencode_search(sid, f"{t}-s{i}", q)
    for i in range(6):
        url = f"https://docs.example.test/v822/{i}"
        start(sid, f"{t}-f{i}", url, "fetch", {"url": url})
        done(sid, f"{t}-f{i}")
    start(sid, f"{t}-x", "printf v822", "execute", {"command": "printf v822"})
    done(sid, f"{t}-x")
    for i, kind in enumerate(["scout", "drafter", "scout", "drafter", "scout"]):
        subagent(sid, f"{t}-a{i}", f"Synthetic task {i}", "think",
                 {"description": f"Synthetic task {i}", "prompt": "synthetic", "subagent_type": kind})
    start(sid, f"{t}-n", "ticket_lookup", "other",
          {"filter": {"agent_type": "nested-false", "state": "open"},
           "rows": [{"agentType": "nested-false-array"}]})
    done(sid, f"{t}-n")


def repeated(sid, t):
    # A completed snapshot delivered three times, plus a late title change.
    opencode_search(sid, f"{t}-r0", "repeat once")
    done(sid, f"{t}-r0", "Parallel Web Search: repeat once")
    done(sid, f"{t}-r0", "Parallel Web Search: repeat once", status="failed")
    upd(sid, f"{t}-r0", title="Parallel Web Search: renamed after completion")
    # Partial updates: title then input in separate in_progress updates; completion carries neither.
    start(sid, f"{t}-r1", "websearch", "other")
    upd(sid, f"{t}-r1", status="in_progress", title="Parallel Web Search: split update")
    upd(sid, f"{t}-r1", status="in_progress", raw={"query": "split update"})
    done(sid, f"{t}-r1")
    # Completed first, then a stray in_progress for the same id.
    start(sid, f"{t}-r2", "Parallel Web Search: early finish", "other",
          {"query": "early finish"}, status="completed")
    upd(sid, f"{t}-r2", status="in_progress")
    done(sid, f"{t}-r2")
    # A failed call counts too.
    start(sid, f"{t}-r3", "websearch", "other", {"query": "failure path"})
    done(sid, f"{t}-r3", "Parallel Web Search: failure path", status="failed")
    # Never finished: must not count.
    start(sid, f"{t}-r4", "websearch", "other", {"query": "never finished"})


def unknown(sid, t):
    start(sid, f"{t}-u0", "frobnicate", "other", {"level": 3})
    done(sid, f"{t}-u0")
    start(sid, f"{t}-u1", "", "other", {"x": "y"})
    done(sid, f"{t}-u1")
    start(sid, f"{t}-u2", "only argument", "other", {"q": "only argument"})
    done(sid, f"{t}-u2")
    start(sid, f"{t}-u3", "Mystery Tool: abc", "other", {})
    done(sid, f"{t}-u3")
    start(sid, f"{t}-u4", "Mystery Tool: def", "other", {})
    done(sid, f"{t}-u4")
    start(sid, f"{t}-u5", "Tool: synthetic-mcp/lookup", "other",
          {"server": "synthetic-mcp", "tool": "lookup", "arguments": {"id": "42"}})
    done(sid, f"{t}-u5")


def prefixes(sid, t):
    for cid, title, raw in [
        ("p0", "Alpha Lookup: one", {"q": "one"}),
        ("p1", "Beta Lookup: two", {"q": "two"}),
        ("p2", "Web Search: three", {"query": "three"}),
        ("p3", "Web Search Pro: four", {"query": "four"}),
        ("p4", "Search: five", {"query": "five"}),
        ("p5", "Search Docs: six", {"query": "six"}),
        ("p6", "Search Docs: seven", {"query": "seven"}),
    ]:
        start(sid, f"{t}-{cid}", title, "other", raw)
        done(sid, f"{t}-{cid}")


def variants(sid, t):
    rows = [
        ("v0", 'Parallel Web Search "quoted form"', "quoted form"),
        ("v1", "Parallel Web Search “curly form”", "curly form"),
        ("v2", "Parallel Web Search (paren form)", "paren form"),
        ("v3", "Parallel Web Search bare form", "bare form"),
        ("v4", "Parallel Web Search: Search web for search", "Search web for search"),
        ("v5", "Parallel Web Search: Case Differs", "case differs"),
        ("v6", "Parallel Web Search: truncated query that goes on…", "truncated query that goes on and on"),
        ("v7", "Parallel Web Search:   padded   ", "  padded  "),
        ("v8", "Parallel Web Search [bracket form]", "bracket form"),
    ]
    for cid, title, query in rows:
        opencode_search(sid, f"{t}-{cid}", query, title)


def replay(sid, t):
    # Replay-shaped: completed snapshots only, no rawInput, no earlier title.
    for i, q in enumerate(["replayed alpha", "replayed beta", "replayed gamma"]):
        start(sid, f"{t}-l{i}", f"Parallel Web Search: {q}", "other", status="completed")
    start(sid, f"{t}-l3", "Synthetic replay task", "think", status="completed")


def replayout(sid, t):
    # Replay-shaped with output but no rawInput and no earlier title.
    for i, q in enumerate(["replayed alpha", "replayed beta", "replayed gamma"]):
        up(sid, {"sessionUpdate": "tool_call", "toolCallId": f"{t}-m{i}",
                 "title": f"Parallel Web Search: {q}", "kind": "other", "status": "completed",
                 "content": [{"type": "content", "content": {"type": "text", "text": "synthetic output"}}]})


def wrapped(sid, t):
    cases = [
        ("w0", "Tool: synthetic-mcp/delegate", "other",
         {"server": "synthetic-mcp", "tool": "delegate", "arguments": {"subagent_type": "wrapped-mcp"}}),
        ("w1", "batch_tasks", "other", {"tasks": [{"subagent_type": "wrapped-batch"}]}),
        ("w2", "Synthetic json string", "think", {"input": json.dumps({"subagent_type": "wrapped-string"})}),
        ("w3", "Synthetic blank type", "think", {"subagent_type": "   ", "prompt": "x"}),
        ("w4", "Synthetic top-level", "think", {"agent_type": " padded-top "}),
        ("w5", "Synthetic camel", "think", {"agentType": "camel-top"}),
        ("w6", "issue_filter", "other", {"filter": {"agent_type": "nested-false"}}),
        ("w7", "Synthetic order", "think", {"subagent_type": "scout"}),
        ("w8", "Synthetic number", "think", {"subagent_type": 7}),
    ]
    for cid, title, kind, raw in cases:
        subagent(sid, f"{t}-{cid}", title, kind, raw)


def overcut(sid, t):
    # Two distinct generic tools whose enum-like argument repeats the last word of the name.
    for cid, title, raw in [
        ("o0", "Weather Report", {"format": "Report"}),
        ("o1", "Weather Alert", {"level": "Alert"}),
        ("o2", "Weather Report", {"format": "Report"}),
    ]:
        start(sid, f"{t}-{cid}", title, "other", raw)
        done(sid, f"{t}-{cid}")


def oneword(sid, t):
    # One-word arguments after punctuation still cut; the title keeps the tool name.
    for cid, title, raw in [
        ("k0", "Lookup: alpha", {"q": "alpha"}),
        ("k1", 'Lookup "beta"', {"q": "beta"}),
        ("k2", "Lookup (gamma)", {"q": "gamma"}),
        ("k3", "Lookup [delta]", {"q": "delta"}),
        ("k4", "Lookup = epsilon", {"q": "epsilon"}),
    ]:
        start(sid, f"{t}-{cid}", title, "other", raw)
        done(sid, f"{t}-{cid}")


def bare(sid, t):
    # Bare (space-only) titles with multi-word queries, OpenCode-shaped.
    for cid, query in [("b0", "bare form one"), ("b1", "bare form two"), ("b2", "third bare query")]:
        opencode_search(sid, f"{t}-{cid}", query, f"Parallel Web Search {query}")


def mixed(sid, t):
    core(sid, t + "c")
    overcut(sid, t + "o")
    oneword(sid, t + "k")
    bare(sid, t + "b")


def residual(sid, t):
    # Bare titles with one-word queries: no punctuation, so no cut.
    for cid, query in [("e0", "rust"), ("e1", "tokio")]:
        opencode_search(sid, f"{t}-{cid}", query, f"Docs Search {query}")
    # A multi-word argument equal to the last two words of each name.
    for cid, title, raw in [
        ("e2", "Site Web Search", {"scope": "Web Search"}),
        ("e3", "Site Image Search", {"scope": "Image Search"}),
    ]:
        start(sid, f"{t}-{cid}", title, "other", raw)
        done(sid, f"{t}-{cid}")
    # One-word argument equal to the name's last word, after punctuation.
    for cid, title, raw in [
        ("e4", "Weather: Report", {"format": "Report"}),
        ("e5", "Weather: Alert", {"level": "Alert"}),
    ]:
        start(sid, f"{t}-{cid}", title, "other", raw)
        done(sid, f"{t}-{cid}")
    # Two one-word arguments, space-separated, at the end of the title.
    start(sid, f"{t}-e6", "Weather Report daily", "other", {"format": "Report", "period": "daily"})
    done(sid, f"{t}-e6")


SCENARIOS = {"mixed": [mixed], "oneword": [oneword], "bare": [bare], "residual": [residual], "overcut": [overcut], "replayout": [replayout], "core": [core], "repeated": [repeated], "unknown": [unknown],
             "prefixes": [prefixes], "variants": [variants], "replay": [replay],
             "wrapped": [wrapped],
             "all": [core, repeated, unknown, prefixes, variants, replay, wrapped]}

turn = 0
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    message = json.loads(line)
    method = message.get("method")
    if "id" not in message or method is None:
        continue
    rid = message["id"]
    if method == "initialize":
        result = {"protocolVersion": 1, "agentCapabilities": {"loadSession": False},
                  "authMethods": [], "agentInfo": {"name": "v822-synthetic", "version": "0.0.1"}}
    elif method == "session/new":
        result = {"sessionId": f"v822-{SCENARIO}-session"}
    elif method == "session/prompt":
        turn += 1
        sid = message["params"]["sessionId"]
        for fn in SCENARIOS[SCENARIO]:
            fn(sid, f"t{turn}-{fn.__name__}")
        up(sid, {"sessionUpdate": "agent_message_chunk",
                 "content": {"type": "text", "text": "V822 scenario finished."}})
        result = {"stopReason": "end_turn"}
    else:
        send({"jsonrpc": "2.0", "id": rid,
              "error": {"code": -32601, "message": f"method not found: {method}"}})
        continue
    send({"jsonrpc": "2.0", "id": rid, "result": result})
