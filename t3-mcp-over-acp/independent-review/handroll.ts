// Real Handroll stdio against an isolated scripted loopback /acp WebSocket.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { resolve } from "node:path";
import assert from "node:assert/strict";
const [stable, next] = process.argv.slice(2).map((x) => resolve(x));
for (const [exe, mode] of [
	[stable, "cloud"],
	[stable, "remote"],
	[next, "cloud"],
]) {
	const home = mkdtempSync(process.cwd() + "/peer-");
	writeFileSync(
		home + "/.nori-config.json",
		JSON.stringify({
			auth: { idToken: "synthetic-only", idTokenExpiresAt: 4102444800000 },
		}),
	);
	const paths = [],
		received = [],
		frames = [];
	let ws,
		opens = 0;
	const server = Bun.serve({
		port: 0,
		hostname: "127.0.0.1",
		fetch(req, s) {
			paths.push(new URL(req.url).pathname);
			if (req.headers.get("upgrade") === "websocket") {
				if (mode === "cloud")
					assert.equal(
						req.headers.get("authorization"),
						"Bearer synthetic-only",
					);
				if (
					s.upgrade(req, {
						headers: { "Acp-Connection-Id": "fixture-" + opens },
					})
				)
					return;
			}
			return Response.json({
				agentCapabilities: {
					mcpCapabilities: { acp: true },
					loadSession: true,
				},
			});
		},
		websocket: {
			open(sock) {
				ws = sock;
				opens++;
			},
			message(sock, line) {
				const m = JSON.parse(String(line));
				received.push(m);
				const result =
					m.method === "initialize"
						? {
								protocolVersion: 1,
								agentCapabilities: {
									mcpCapabilities: { acp: true },
									sessionCapabilities: { resume: {} },
								},
							}
						: m.method === "session/new"
							? { sessionId: "conversation" }
							: {};
				if (m.id != null && m.method)
					sock.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result }));
			},
		},
	});
	const host = "127.0.0.1:" + server.port;
	const child = spawn(
		exe,
		[
			"acp",
			"--type",
			mode,
			...(mode === "cloud"
				? ["--org", "http://" + host]
				: ["--endpoint", "ws://" + host + "/acp"]),
		],
		{
			env: { HOME: home, PATH: process.env.PATH, NORI_CLOUD_TRANSPORT: "acp" },
			cwd: home,
		},
	);
	createInterface({ input: child.stdout }).on("line", (line) =>
		frames.push(JSON.parse(line)),
	);
	child.stderr.on("data", (b) => {
		if (process.env.DEBUG) process.stderr.write(b);
	});
	const send = (m) =>
		child.stdin.write(JSON.stringify({ jsonrpc: "2.0", ...m }) + "\n");
	const peer = (m) => ws.send(JSON.stringify({ jsonrpc: "2.0", ...m }));
	const wait = async (f) => {
		for (let i = 0; i < 500; i++) {
			if (f()) return f();
			await Bun.sleep(10);
		}
		throw Error(JSON.stringify({ paths, received, frames }));
	};
	const init = {
		protocolVersion: 2,
		info: { name: "synthetic", version: "0.1.16" },
		clientInfo: { name: "synthetic", version: "0.1.16" },
		capabilities: {},
		clientCapabilities: {},
	};
	try {
		send({ id: 1073741824, method: "initialize", params: init });
		const hello = await wait(() => frames.find((m) => m.id === 1073741824));
		const capable =
			hello.result?.agentCapabilities?.mcpCapabilities?.acp === true;
		const summary = {
			release: exe === stable ? "stable" : "next",
			mode,
			paths,
			capable,
		};
		if (exe === stable && mode === "cloud") {
			assert(!capable);
			assert.equal(opens, 0);
			console.log(JSON.stringify(summary));
			continue;
		}
		assert(capable);
		assert.deepEqual(received[0].params, init);
		const setup = {
			cwd: "/synthetic",
			mcpServers: [{ type: "acp", serverId: "t3-code", name: "t3-code" }],
		};
		send({ id: 2, method: "session/new", params: setup });
		await wait(() => frames.find((m) => m.id === 2));
		assert.deepEqual(received[1].params, setup);
		const ask = async (id, method, params) => {
			const pos = frames.length;
			peer({ id, method, params });
			const m = await wait(() =>
				frames.slice(pos).find((m) => m.method === method),
			);
			assert.deepEqual(m.params, params);
			return m.id;
		};
		const connected = await ask("connect", "mcp/connect", {
			serverId: "t3-code",
			sessionId: "conversation",
		});
		send({ id: connected, result: { connectionId: "client-link" } });
		await wait(() =>
			received.find(
				(m) => m.id === "connect" && m.result.connectionId === "client-link",
			),
		);
		const msg = {
			connectionId: "client-link",
			method: "tools/call",
			params: { name: "echo", arguments: {} },
			toolCallId: "turn-call",
			sessionId: "conversation",
		};
		const first = await ask("one", "mcp/message", msg);
		const second = await ask("two", "mcp/message", {
			...msg,
			method: "tools/list",
		});
		send({ id: second, result: { tools: [] } });
		send({ id: first, result: { content: [] } });
		await wait(() => received.find((m) => m.id === "one" && m.result.content));
		assert(received.find((m) => m.id === "two").result.tools);
		const note = {
			connectionId: "client-link",
			method: "notifications/tools/list_changed",
		};
		peer({ method: "mcp/message", params: note });
		await wait(() =>
			frames.find((m) => !("id" in m) && m.params?.method === note.method),
		);
		send({ method: "mcp/message", params: note });
		send({
			id: 3,
			method: "mcp/message",
			params: { connectionId: "client-link", method: "roots/list" },
		});
		await wait(() => frames.find((m) => m.id === 3 && m.result));
		assert(
			received.some((m) => !("id" in m) && m.params?.method === note.method),
		);
		if (mode === "cloud") {
			const exposed = await ask("pending", "mcp/message", msg);
			ws.terminate();
			await wait(() =>
				frames.find(
					(m) =>
						m.method === "$/cancel_request" && m.params.requestId === exposed,
				),
			);
			const resume = await wait(() =>
				received.find((m) => m.method === "session/resume"),
			);
			assert.deepEqual(resume.params, { ...setup, sessionId: "conversation" });
			await wait(() =>
				frames.find(
					(m) =>
						m.params?.update?._meta?.nori?.connection?.status === "connected",
				),
			);
			assert.equal(
				frames.filter((m) => m.params?.method === "tools/call").length,
				2,
			);
		}
		const dc = await ask("dc", "mcp/disconnect", {
			connectionId: "client-link",
		});
		send({ id: dc, result: {} });
		await wait(() => received.find((m) => m.id === "dc"));
		console.log(
			JSON.stringify({
				...summary,
				opens,
				pass: "declaration, duplex messages, correlation, close",
				recovery: opens === 2,
			}),
		);
	} finally {
		child.stdin.end();
		child.kill();
		server.stop(true);
		await child.exited;
		rmSync(home, { recursive: true, force: true });
	}
}
