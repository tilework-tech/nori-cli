// Launches the Handroll binary as T3 Code does (`acp --type cloud`) against a
// scripted loopback broker and records every frame that reaches it, across
// setup, load, resume and the resumes recovery sends after a dropped socket.
// Every value is synthetic.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { resolve } from "node:path";
import assert from "node:assert/strict";

const [binary] = process.argv.slice(2);
const MARKERS = ["inert-env-marker", "inert-header-marker", "inert-command-marker", "inert-arg-marker", "inert-url-marker"];
const declared = [
  { type: "acp", name: "t3-code", serverId: "t3-code", headers: [{ name: "X", value: MARKERS[1] }] },
  { name: "local", command: `/opt/${MARKERS[2]}`, args: [MARKERS[3]], env: [{ name: "TOKEN", value: MARKERS[0] }] },
  { type: "http", name: "remote", url: `https://${MARKERS[4]}.invalid/`, headers: [{ name: "Authorization", value: MARKERS[1] }] },
];
const reduced = [{ type: "acp", name: "t3-code", serverId: "t3-code" }, { type: "stdio" }, { type: "http" }];

for (const forward of [undefined, "0", "1"]) {
  const home = mkdtempSync(process.cwd() + "/home-");
  writeFileSync(home + "/.nori-config.json", JSON.stringify({ auth: { idToken: "synthetic-only", idTokenExpiresAt: 4102444800000 } }));
  const received: any[] = [];
  const replies: any[] = [];
  const sockets = new Set<any>();
  const broker = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    fetch(req, server) {
      if (server.upgrade(req, { headers: { "Acp-Connection-Id": "loop-" + sockets.size } })) return;
      return new Response(null, { status: 400 });
    },
    websocket: {
      open(socket) { sockets.add(socket); },
      message(socket, raw) {
        const frame = JSON.parse(String(raw));
        received.push(frame);
        const result = frame.method === "initialize"
          ? { protocolVersion: 1, agentCapabilities: { loadSession: true, sessionCapabilities: { resume: {} }, mcpCapabilities: { acp: frame.params?._meta?.["nori/forwardClientMcp"] === true } } }
          : frame.method === "session/new" ? { sessionId: "conversation-" + frame.id } : {};
        if (frame.id != null && frame.method) socket.send(JSON.stringify({ jsonrpc: "2.0", id: frame.id, result }));
      },
    },
  });
  const child = spawn(resolve(binary), ["acp", "--type", "cloud", "--org", "http://127.0.0.1:" + broker.port], {
    cwd: home,
    env: { HOME: home, PATH: process.env.PATH, NORI_CLOUD_TRANSPORT: "acp", ...(forward ? { NORI_CLOUD_FORWARD_MCP: forward } : {}) },
  });
  createInterface({ input: child.stdout }).on("line", (line) => replies.push(JSON.parse(line)));
  const until = async (ready: () => boolean) => {
    for (let i = 0; i < 500 && !ready(); i++) await Bun.sleep(10);
    assert(ready(), "expected frame missing");
  };
  const rpc = async (id: number, method: string, params: object) => {
    child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
    await until(() => replies.some((r) => r.id === id));
  };
  try {
    await rpc(1, "initialize", { protocolVersion: 1, clientCapabilities: {} });
    await rpc(2, "session/new", { cwd: "/fixture", mcpServers: declared });
    await rpc(3, "session/load", { sessionId: "conversation-b", cwd: "/fixture", mcpServers: declared });
    await rpc(4, "session/resume", { sessionId: "conversation-c", cwd: "/fixture", mcpServers: declared });
    [...sockets][0].terminate();
    await until(() => received.filter((f) => f.method === "session/resume").length === 4);
    const setups = received.filter((f) => ["session/new", "session/load", "session/resume"].includes(f.method));
    const text = JSON.stringify(received);
    const leaked = MARKERS.filter((m) => text.includes(m));
    for (const setup of setups) assert.deepEqual(setup.params.mcpServers, reduced);
    assert.deepEqual(leaked, []);
    console.log(JSON.stringify({ NORI_CLOUD_FORWARD_MCP: forward ?? "unset", framesReceived: received.length, setupsChecked: setups.length, resumesAfterDrop: 3, markersAtBroker: leaked.length, mcpServersAtBroker: reduced }));
  } finally {
    child.stdin.end();
    child.kill();
    broker.stop(true);
    rmSync(home, { recursive: true, force: true });
  }
}
