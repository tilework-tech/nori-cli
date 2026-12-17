#!/usr/bin/env python3
"""Exercise nori's interactive session picker against a synthetic, cwd-filtering broker."""

import argparse
import asyncio
import base64
import hashlib
import json
import os
import shlex
import struct
import tempfile
from pathlib import Path

TITLE = "Synthetic orchard target"
TARGET = "transcript-synthetic-page-two"
CURSOR = "synthetic-page-two"
REMOTE = "/workspace/cloud-orchard"
ROWS = [
    {"sessionId": "transcript-synthetic-first", "title": "Synthetic orchard decoy", "cwd": REMOTE,
     "updatedAt": "2026-12-15T10:00:00Z", "_meta": {"nori": {"sessionType": "cli"}}},
    {"sessionId": TARGET, "title": TITLE, "cwd": REMOTE,
     "updatedAt": "2026-12-16T10:00:00Z", "_meta": {"nori": {"sessionType": "cli", "purpose": "onboarding"}}},
]


async def read_frame(reader):
    opcode, length = await reader.readexactly(2)
    assert length & 128, "client frame must be masked"
    size = length & 127
    if size == 126:
        size, = struct.unpack("!H", await reader.readexactly(2))
    elif size == 127:
        size, = struct.unpack("!Q", await reader.readexactly(8))
    assert size <= 1024 * 1024
    mask = await reader.readexactly(4)
    data = await reader.readexactly(size)
    return opcode & 15, bytes(value ^ mask[index % 4] for index, value in enumerate(data))


async def send_frame(writer, opcode, data):
    size = len(data)
    length = bytes([size]) if size < 126 else b"\x7e" + struct.pack("!H", size)
    writer.write(bytes([0x80 | opcode]) + length + data)
    await writer.drain()


class Broker:
    def __init__(self):
        self.trace = []
        self.errors = []
        self.created = asyncio.Event()
        self.attached = asyncio.Event()

    def respond(self, message):
        method = message.get("method")
        params = message.get("params", {})
        entry = {"method": method}
        if method == "initialize":
            entry["client"] = params.get("clientInfo", {}).get("name")
            reply = {"protocolVersion": 1, "authMethods": [],
                     "agentInfo": {"name": "synthetic-broker", "version": "1"},
                     "agentCapabilities": {"loadSession": True, "sessionCapabilities": {"list": {}, "resume": {}, "close": {}}}}
        elif method == "session/list":
            matches = [row for row in ROWS if params.get("cwd") in (None, row["cwd"])]
            cursor = params.get("cursor")
            assert cursor in (None, CURSOR), cursor
            offset = int(cursor == CURSOR)
            page = matches[offset:offset + 1]
            reply = {"sessions": page}
            if offset + 1 < len(matches):
                reply["nextCursor"] = CURSOR
            entry.update(params=params, emitted=[row["sessionId"] for row in page], nextCursor=reply.get("nextCursor"))
        elif method in ("session/load", "session/resume"):
            entry["sessionId"] = params.get("sessionId")
            self.attached.set()
            reply = {}
        elif method == "session/new":
            entry["params"] = params
            self.created.set()
            reply = {"sessionId": "synthetic-fresh"}
        else:
            reply = {}
        self.trace.append(entry)
        return reply

    async def handle(self, reader, writer):
        try:
            assert await reader.readline() == b"GET /acp HTTP/1.1\r\n"
            headers = {}
            while (line := await reader.readline()).strip():
                key, value = line.split(b":", 1)
                headers[key.lower()] = value.strip()
            assert headers[b"authorization"] == b"Bearer synthetic-picker-token"
            accept = base64.b64encode(hashlib.sha1(
                headers[b"sec-websocket-key"] + b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
            ).digest())
            writer.write(b"HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n"
                         b"Sec-WebSocket-Accept: " + accept + b"\r\nAcp-Connection-Id: synthetic-picker\r\n\r\n")
            await writer.drain()
            while True:
                opcode, data = await read_frame(reader)
                if opcode == 8:
                    return
                if opcode == 9:
                    await send_frame(writer, 10, data)
                    continue
                assert opcode == 1
                message = json.loads(data)
                if "method" in message:
                    reply = self.respond(message)
                    if "id" in message:
                        frame = {"jsonrpc": "2.0", "id": message["id"], "result": reply}
                        await send_frame(writer, 1, json.dumps(frame).encode())
        except (asyncio.IncompleteReadError, ConnectionResetError, BrokenPipeError):
            pass
        except Exception as error:
            self.errors.append(repr(error))
        finally:
            writer.close()


class Terminal:
    def __init__(self, directory):
        self.socket = str(directory / "tmux.sock")
        self.session = "picker-" + str(os.getpid())

    async def tmux(self, *args, check=True):
        process = await asyncio.create_subprocess_exec(
            "tmux", "-S", self.socket, "-f", "/dev/null", *args,
            stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.STDOUT,
        )
        output, _ = await process.communicate()
        text = output.decode(errors="replace")
        if check and process.returncode:
            raise RuntimeError(text)
        return text

    async def start(self, cwd, program):
        await self.tmux("new-session", "-d", "-s", self.session, "-x", "120", "-y", "40",
                        "-c", str(cwd), "exec " + shlex.join(program))
        await self.tmux("set-option", "-t", self.session, "status", "off")

    async def screen(self):
        return await self.tmux("capture-pane", "-p", "-t", self.session)

    async def send(self, value, literal=False):
        options = ["-l"] if literal else []
        await self.tmux("send-keys", "-t", self.session, *options, value)

    async def wait_screen(self, predicate, timeout=20):
        try:
            async with asyncio.timeout(timeout):
                while True:
                    screen = await self.screen()
                    if predicate(screen):
                        return screen
                    await asyncio.sleep(0.05)
        except TimeoutError:
            raise RuntimeError("Unexpected picker screen:\n" + await self.screen()) from None


async def run(args):
    broker = Broker()
    server = await asyncio.start_server(broker.handle, "127.0.0.1", 0)
    async with server, asyncio.timeout(55):
        with tempfile.TemporaryDirectory(dir="/tmp", prefix="synthetic-picker-") as directory:
            root = Path(directory)
            home, local = root / "home", root / "local-project"
            home.mkdir()
            local.mkdir()
            token = {"auth": {"idToken": "synthetic-picker-token", "idTokenExpiresAt": 4102444800000}}
            (home / ".nori-config.json").write_text(json.dumps(token))
            url = "http://127.0.0.1:" + str(server.sockets[0].getsockname()[1])
            env = {"HOME": str(home), "PATH": "/usr/local/bin:/usr/bin:/bin", "LANG": "C.UTF-8",
                   "TERM": "xterm-256color", "NORI_SESSIONS_URL": url, "NORI_HANDROLL_BIN": str(args.handroll.resolve()),
                   "NORI_CLOUD_TRANSPORT": "acp", "NORI_NO_ANALYTICS": "1", "DO_NOT_TRACK": "1",
                   "HTTPS_PROXY": "http://127.0.0.1:1", "HTTP_PROXY": "http://127.0.0.1:1",
                   "ALL_PROXY": "http://127.0.0.1:1", "NO_PROXY": "127.0.0.1,localhost"}
            command = ["cloud"]
            if args.expect == "local-filtered":
                command = ["--agent", "orchard-local"]
                config_dir = home / ".nori/cli"
                config_dir.mkdir(parents=True)
                (config_dir / "config.toml").write_text(
                    'agent = "orchard-local"\n[[agents]]\nname = "Synthetic Orchard"\nslug = "orchard-local"\n'
                    '[agents.distribution.local]\ncommand = ' + json.dumps(str(args.handroll.resolve())) +
                    '\nargs = ["cloud-acp", "--org", ' + json.dumps(url) + ']\n'
                )
            program = ["/usr/bin/env", "-i", *(key + "=" + value for key, value in env.items()),
                       str(args.cli.resolve()), *command, "--skip-welcome", "--skip-trust-directory"]
            terminal = Terminal(root)
            try:
                await terminal.start(local, program)
                if args.expect == "local-filtered":
                    await asyncio.wait_for(broker.created.wait(), 12)
                    await terminal.wait_screen(lambda screen: "Synthetic Orchard" in screen)
                    await terminal.send("/resume", literal=True)
                    await terminal.send("Enter")
                    screen = await terminal.wait_screen(lambda s: "Enter run" in s or "Start a new session" in s)
                    if "Enter run" in screen:
                        await terminal.send("Enter")
                screen = await terminal.wait_screen(lambda text: "Start a new session" in text)
                lists = [entry for entry in broker.trace if entry["method"] == "session/list"]
                if args.expect == "visible":
                    assert [entry["params"] for entry in lists] == [{}, {"cursor": CURSOR}], lists
                    assert lists[0]["emitted"] == [ROWS[0]["sessionId"]] and lists[1]["emitted"] == [TARGET], lists
                    assert TITLE in screen and ROWS[0]["title"] in screen, screen
                    await terminal.send("/" + TITLE, literal=True)
                    filtered = await terminal.wait_screen(lambda s: TITLE in s and ROWS[0]["title"] not in s)
                    screen += "\nAfter searching for the second-page title\n" + filtered
                    await terminal.send("Enter")
                    await asyncio.wait_for(broker.attached.wait(), 7)
                    selected = [entry for entry in broker.trace if entry["method"] in ("session/load", "session/resume")]
                    assert [entry["sessionId"] for entry in selected] == [TARGET], selected
                else:
                    assert lists and all(entry["params"].get("cwd") == str(local) and not entry["emitted"] for entry in lists), lists
                    assert TITLE not in screen and "no resumable sessions" in screen, screen
                    if args.expect == "local-filtered":
                        assert len(lists) >= 2, lists
                assert not broker.errors, broker.errors
                args.output.mkdir(parents=True, exist_ok=True)
                trace = json.dumps(broker.trace, indent=2).replace(str(local), "<local-project>")
                (args.output / "wire.json").write_text(trace + "\n")
                (args.output / "picker.txt").write_text(screen.replace(str(local), "<local-project>").strip("\n") + "\n")
                print("PASS", args.expect, args.output)
            finally:
                await terminal.tmux("kill-server", check=False)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--handroll", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--expect", choices=["filtered", "visible", "local-filtered"], required=True)
    asyncio.run(run(parser.parse_args()))
