// Loopback ACP receiver measuring what crosses the connector boundary.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { resolve } from "node:path";
import assert from "node:assert/strict";
const [exe, kind] = process.argv.slice(2);
const key = "nori/forwardClientMcp";
for (const value of ["1", "0", "unset"]) {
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
				...(value === "unset" ? {} : { NORI_CLOUD_FORWARD_MCP: value }),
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
	async function rpc(id: number, method: string, params: object) {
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
		const acp = { type: "acp", name: "t3-code", serverId: "t3-code" };
		const extras = { _meta: { source: "meta-marker" } };
		const servers = [
			{ ...acp, ...extras },
			{
				name: "local-marker",
				command: "/command-marker",
				args: ["arg-marker"],
				env: [{ name: "MARK", value: "env-marker" }],
			},
			...["http", "sse"].map((type) => ({
				name: "endpoint-marker",
				type,
				url: "https://url-marker.invalid",
				headers: [{ name: "MARK", value: "header-marker" }],
			})),
			{ type: "other", name: "other-marker", ...extras },
		];
		const reduced = [
			acp,
			...["stdio", "http", "sse", "other"].map((type) => ({ type })),
		];
		const params = { cwd: "/fixture", mcpServers: servers };
		await rpc(2, "session/new", params);
		await rpc(3, "session/load", { ...params, sessionId: "load" });
		await rpc(4, "session/resume", { ...params, sessionId: "resume" });
		[...links][0].terminate();
		const matching = (method: string) =>
			messages.filter((m) => m.method === method);
		await until(() => matching("session/resume").length === 4);
		const init = matching("initialize");
		assert.equal(init.length, 2);
		const requested = init.map((m) => m.params._meta[key] === true);
		const automatic = value === "1";
		assert.deepEqual(requested, [automatic, automatic]);
		assert(init.every((m) => m.params._meta["example/keep"] === true));
		const setups = messages.filter((m) =>
			/^session\/(new|load|resume)$/.test(m.method),
		);
		assert.deepEqual(
			setups.map((m) => m.method.slice(8)),
			["new", "load", "resume", "resume", "resume", "resume"],
		);
		const recovered = setups
			.slice(3)
			.map((m) => m.params.sessionId)
			.sort();
		assert.deepEqual(
			recovered,
			[
				"load",
				"resume",
				client.find((m) => m.id === 2).result.sessionId,
			].sort(),
		);
		const expected = kind === "previous" ? servers : reduced;
		for (const m of setups) assert.deepEqual(m.params.mcpServers, expected);
		const withMarkers = setups.filter((m) =>
			JSON.stringify(m).includes("-marker"),
		).length;
		assert.equal(withMarkers, kind === "previous" ? 6 : 0);
		console.log(
			JSON.stringify({
				kind,
				value,
				requested,
				otherMetaPreserved: true,
				initial: ["new", "load", "resume"],
				recovered: recovered.length,
				exactMatches: setups.length,
				framesWithMarkers: withMarkers,
			}),
		);
	} finally {
		child.stdin.end();
		child.kill();
		server.stop(true);
		rmSync(home, { recursive: true, force: true });
	}
}
