#!/usr/bin/env python3
"""Synthetic local stdio ACP agent used as the non-cloud control.

Advertises session/list + loadSession, logs every session/list params object,
and owns two rows under a foreign directory plus one under $LOCAL_AGENT_HOME_CWD.
Usage: local_agent.py <wire-log.jsonl>
"""
import json, os, sys

WIRE = sys.argv[1]
HERE = os.environ.get("LOCAL_AGENT_HOME_CWD", "/nonexistent")
ROWS = [("loc-foreign-1", "/elsewhere/synthetic", "Synthetic foreign one"),
        ("loc-foreign-2", "/elsewhere/synthetic", "Synthetic foreign two"),
        ("loc-here", HERE, "Synthetic same-folder row")]


def out(obj):
    sys.stdout.write(json.dumps(obj) + "\n"); sys.stdout.flush()


for line in sys.stdin:
    f = json.loads(line)
    m, i, p = f.get("method"), f.get("id"), f.get("params") or {}
    if m == "session/list":
        with open(WIRE, "a") as fh:
            fh.write(json.dumps({"method": m, "params": p}) + "\n")
        rows = [r for r in ROWS if p.get("cwd") in (None, r[1])]
        out({"jsonrpc": "2.0", "id": i, "result": {"sessions": [
            {"sessionId": r[0], "cwd": r[1], "title": r[2]} for r in rows]}})
    elif m == "initialize":
        out({"jsonrpc": "2.0", "id": i, "result": {"protocolVersion": 1, "agentCapabilities": {
            "loadSession": True, "sessionCapabilities": {"list": {}}}, "authMethods": [],
            "agentInfo": {"name": "synthetic-local", "version": "0.0.0"}}})
    elif m == "session/new":
        out({"jsonrpc": "2.0", "id": i, "result": {"sessionId": "loc-new"}})
    elif i is not None and m is not None:
        out({"jsonrpc": "2.0", "id": i, "result": {}})
