#!/usr/bin/env python3
"""Synthetic loopback broker `/acp`, reused from nori-cli #847 proofs.

Added for the ACP-default PR: every HTTP request is logged (a `legacy`
transport shows up as non-`/acp` paths), `session/new` logs `mcpServers`, and
MIRROR_MCP_CHECK=1 mirrors broker-v0.157.0 agent.ts:364, which refuses a
non-empty `mcpServers` on `session/new`.

Catalog (all synthetic): five rows for the signed-in token over three pages,
every row under a remote workspace that never exists on the client. A sixth
row belongs to another token and is never returned: scoping is by bearer
token, as on the real broker. A `cwd` filter, when sent, is applied exactly.

Usage: broker.py <port-file> <wire-log.jsonl>
"""
import asyncio, json, os, sys
import websockets

PORT_FILE, WIRE = sys.argv[1], sys.argv[2]
OWNER = "Bearer synthetic-token-alice"
REMOTE = "/home/worker/synthetic-remote-ws"
CATALOG = [
    ("tr-syn-a1", "Synthetic alpha notes", OWNER),
    ("tr-syn-a2", "Synthetic beta notes", OWNER),
    ("tr-syn-a3", "Synthetic gamma notes", OWNER),
    ("tr-syn-a4", "Synthetic delta notes", OWNER),
    ("tr-syn-target", "Synthetic orchard target", OWNER),
    ("tr-syn-bob", "Synthetic other-user row", "Bearer synthetic-token-bob"),
]
PAGE = 2
MIRROR_MCP_CHECK = os.environ.get("MIRROR_MCP_CHECK") == "1"


async def http_log(path, headers):
    record({"event": "http", "path": path, "upgrade": headers.get("Upgrade")})
    if path.split("?")[0] != "/acp":
        return (404, [("Content-Type", "text/plain")], b"synthetic: only /acp\n")
    return None


def record(entry):
    with open(WIRE, "a") as fh:
        fh.write(json.dumps(entry) + "\n")


async def handler(ws, path):
    auth = ws.request_headers.get("Authorization")
    record({"event": "dial", "path": path, "auth": auth})
    async for raw in ws:
        f = json.loads(raw)
        m, i, p = f.get("method"), f.get("id"), f.get("params") or {}
        if m is None:
            continue
        entry = {"method": m}
        reply = {}
        if m == "initialize":
            entry["clientInfo"] = (p.get("clientInfo") or {}).get("name")
            reply = {"protocolVersion": 1, "agentCapabilities": {"loadSession": True,
                     "sessionCapabilities": {"list": {}, "resume": {}, "close": {}}},
                     "authMethods": [], "agentInfo": {"name": "synthetic-broker", "version": "0.0.0"}}
        elif m == "session/list":
            entry["params"] = p
            rows = [r for r in CATALOG if r[2] == auth]
            if p.get("cwd") is not None:
                rows = [r for r in rows if p["cwd"] == REMOTE]
            start = int(p.get("cursor") or 0)
            page = rows[start:start + PAGE]
            nxt = str(start + PAGE) if start + PAGE < len(rows) else None
            entry["returned"] = [r[0] for r in page]
            entry["nextCursor"] = nxt
            reply = {"sessions": [{"sessionId": r[0], "cwd": REMOTE, "title": r[1],
                                   "updatedAt": "2026-12-01T00:00:00.000Z"} for r in page]}
            if nxt:
                reply["nextCursor"] = nxt
        elif m in ("session/load", "session/resume"):
            entry["sessionId"], entry["cwd"] = p.get("sessionId"), p.get("cwd")
            owned = any(r[0] == p.get("sessionId") and r[2] == auth for r in CATALOG)
            entry["owned"] = owned
            if not owned:
                record(entry)
                await ws.send(json.dumps({"jsonrpc": "2.0", "id": i, "error": {"code": -32002, "message": "synthetic: not found"}}))
                continue
            if m == "session/load":
                for kind, text in (("user_message_chunk", "synthetic earlier question"),
                                   ("agent_message_chunk", "synthetic earlier answer")):
                    await ws.send(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {
                        "sessionId": p["sessionId"], "update": {"sessionUpdate": kind,
                        "content": {"type": "text", "text": text}}}}))
        elif m == "session/new":
            entry["cwd"] = p.get("cwd")
            entry["mcpServers"] = p.get("mcpServers")
            if MIRROR_MCP_CHECK and p.get("mcpServers"):
                record(entry)
                await ws.send(json.dumps({"jsonrpc": "2.0", "id": i, "error": {"code": -32602,
                    "message": "Client MCP servers cannot be installed on the remote workspace"}}))
                continue
            reply = {"sessionId": "tr-syn-new"}
        elif m == "session/prompt":
            entry["sessionId"] = p.get("sessionId")
            await ws.send(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {
                "sessionId": p["sessionId"], "update": {"sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "synthetic reply on target"}}}}))
            reply = {"stopReason": "end_turn"}
        elif m == "session/close":
            entry["sessionId"] = p.get("sessionId")
        else:
            entry["params"] = p
        record(entry)
        if i is not None:
            await ws.send(json.dumps({"jsonrpc": "2.0", "id": i, "result": reply}))
    record({"event": "closed", "code": ws.close_code})


async def main():
    srv = await websockets.serve(handler, "127.0.0.1", 0, extra_headers={"Acp-Connection-Id": "conn-synthetic"}, process_request=http_log)
    with open(PORT_FILE, "w") as fh:
        fh.write(str(srv.sockets[0].getsockname()[1]))
    await asyncio.Future()

asyncio.run(main())
