// Loopback ACP receiver measuring what crosses the connector boundary.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { resolve } from "node:path";
import assert from "node:assert/strict";
const [exe, kind] = process.argv.slice(2);
const key = "nori/forwardClientMcp";
for (const value of ["1", "0"]) {
	const home = mkdtempSync(process.cwd() + "/loop-");
	writeFileSync(
		home + "/.nori-config.json",
		JSON.stringify({
			auth: { idToken: "synthetic-only", idTokenExpiresAt: 4102444800000 },
		}),
	);
	const messages: any[] = [],
		client: any[] = [];
	const links = new Set<any>();
	const server = Bun.serve({
		hostname: "127.0.0.1",
		port: 0,
		fetch(req, s) {
			assert.equal(req.headers.get("authorization"), "Bearer synthetic-only");
			if (
				s.upgrade(req, {
					headers: { "Acp-Connection-Id": "test-" + links.size },
				})
			)
				return;
			return new Response(null, { status: 400 });
		},
		websocket: {
			open(sock) {
				links.add(sock);
			},
			message(sock, raw) {
				const m = JSON.parse(String(raw));
				messages.push(m);
				const enabled = m.params?._meta?.[key] === true;
				const result =
					m.method === "initialize"
						? {
								protocolVersion: 1,
								agentCapabilities: {
									sessionCapabilities: { resume: {} },
									mcpCapabilities: { acp: enabled },
								},
							}
						: m.method === "session/new"
							? { sessionId: "thread-" + m.id }
							: {};
				if (m.id != null && m.method)
					sock.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result }));
			},
		},
	});
	const child = spawn(
		resolve(exe),
		["acp", "--type", "cloud", "--org", "http://127.0.0.1:" + server.port],
		{
			cwd: home,
			env: {
				HOME: home,
				PATH: process.env.PATH,
				NORI_CLOUD_TRANSPORT: "acp",
				NORI_CLOUD_FORWARD_MCP: value,
			},
		},
	);
	createInterface({ input: child.stdout }).on("line", (line) =>
		client.push(JSON.parse(line)),
	);
	async function until(f: () => boolean) {
		for (let i = 0; i < 500; i++) {
			if (f()) return;
			await Bun.sleep(10);
		}
		throw Error("expected frame missing");
	}
	async function rpc(id: number, method: string, params: any) {
		child.stdin.write(
			JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n",
		);
		await until(() => client.some((x) => x.id === id && x.result));
	}
	try {
		await rpc(1, "initialize", {
			protocolVersion: 1,
			clientCapabilities: {},
			_meta: { "example/keep": true },
		});
		const servers = [
			{
				name: "local",
				command: "/inert",
				args: [],
				env: [{ name: "MARK", value: "env-marker" }],
			},
			{
				name: "remote",
				type: "http",
				url: "https://example.invalid",
				headers: [{ name: "MARK", value: "header-marker" }],
			},
		];
		for (const id of [2, 3])
			await rpc(id, "session/new", { cwd: "/fixture", mcpServers: servers });
		[...links][0].terminate();
		const matching = (method: string) =>
			messages.filter((m) => m.method === method);
		await until(() => matching("session/resume").length === 2);
		const init = matching("initialize");
		assert.equal(init.length, 2);
		const requested = init.map((m) => m.params._meta[key] === true);
		const automatic = kind === "router" && value === "1";
		assert.deepEqual(requested, [automatic, automatic]);
		assert(init.every((m) => m.params._meta["example/keep"] === true));
		const setups = [...matching("session/new"), ...matching("session/resume")];
		assert.equal(setups.length, 4);
		for (const m of setups) assert.deepEqual(m.params.mcpServers, servers);
		console.log(
			JSON.stringify({
				kind,
				value,
				requested,
				otherMetaPreserved: true,
				conversations: 2,
				resumed: 2,
				envAndHeaderAtReceiver: 4,
			}),
		);
	} finally {
		child.stdin.end();
		child.kill();
		server.stop(true);
		rmSync(home, { recursive: true, force: true });
	}
}
