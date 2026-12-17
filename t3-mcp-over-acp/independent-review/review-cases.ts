// Appended to the pinned suite's fixture by run-cases.sh, in a scratch directory.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { writeFileSync } from "node:fs";
import {
	createRemoteTransport,
	serveRemoteTransport,
} from "@/nori-acp-middleman/transport/index.js";
const noteResult = (data: object) =>
	process.stdout.write(JSON.stringify(data) + "\n");
test("loopback /acp negotiation, setup matrix, tool correlation, notifications, close", async () => {
	const transport = createRemoteTransport({
		enabled: async () => true,
		authenticate: async ({ token }) => (token === "fixture" ? identity : null),
		agentFor: (person) => middleman.agentFor(person),
	});
	const listener = serveRemoteTransport({ transport, port: 0 });
	const url = "http://127.0.0.1:" + listener.port + "/acp";
	const frames: any[] = [];
	const binary = process.env.PEER;
	if (binary)
		writeFileSync(
			join(process.env.HOME!, ".nori-config.json"),
			JSON.stringify({
				auth: { idToken: "fixture", idTokenExpiresAt: 4102444800000 },
			}),
		);
	const child = binary
		? spawn(binary, ["acp", "--type", "cloud", "--org", url.slice(0, -4)], {
				env: {
					HOME: process.env.HOME,
					PATH: process.env.PATH,
					NORI_CLOUD_TRANSPORT: "acp",
				},
			})
		: null;
	const ws = child
		? null
		: new WebSocket(url.replace("http", "ws"), {
				headers: { Authorization: "Bearer fixture" },
			});
	const send = (m: any) => {
		const line = JSON.stringify({ jsonrpc: "2.0", ...m });
		if (child) child.stdin.write(line + "\n");
		else ws!.send(line);
	};
	let id = 1073741824;
	const rpc = async (method: string, params: any) => {
		const rid = id++;
		send({ method, params, id: rid });
		await waitFor(() => expect(frames.some((m) => m.id === rid)).toBe(true));
		return frames.find((m) => m.id === rid);
	};
	const declared = { name: "t3-code", type: "acp", serverId: "t3-code" };
	const setup = { cwd: "/fixture", mcpServers: [declared] };
	try {
		expect(
			(await fetch(url, { signal: AbortSignal.timeout(2000) })).status,
		).toBe(401);
		const receive = (data: string) => {
			const m = JSON.parse(data as string);
			frames.push(m);
			if (m.method?.startsWith("mcp/") && m.id != null)
				send({
					id: m.id,
					result:
						m.method === "mcp/connect"
							? { connectionId: "peer" }
							: m.params.method === "tools/list"
								? { tools: [{ name: "echo" }] }
								: m.params.method === "tools/call"
									? { content: [{ type: "text", text: "answer" }] }
									: {},
				});
		};
		if (child) createInterface({ input: child.stdout }).on("line", receive);
		else ws!.onmessage = ({ data }) => receive(String(data));
		if (ws && ws.readyState !== 1)
			await new Promise((res, rej) => {
				ws.onopen = res;
				ws.onerror = rej;
			});
		const info = { name: "synthetic", version: "0.1.16" };
		const init = await rpc("initialize", {
			protocolVersion: 2,
			info,
			clientInfo: info,
			capabilities: {},
			clientCapabilities: {},
		});
		expect(init.result.protocolVersion).toBe(1);
		expect(init.result.agentCapabilities.mcpCapabilities.acp).toBe(true);
		const { sessionId } = (await rpc("session/new", setup)).result;
		const secret = "synthetic-rejection-test";
		for (const method of ["session/new", "session/load", "session/resume"]) {
			for (const entry of [
				{
					command: "/fixture",
					args: [],
					env: [{ name: "canary", value: secret }],
				},
				...["http", "sse"].map((type) => ({
					type,
					url: "https://fixture.invalid",
					headers: [{ name: "canary", value: secret }],
				})),
			]) {
				const rejected = await rpc(method, {
					cwd: "/fixture",
					...(method === "session/new" ? {} : { sessionId }),
					mcpServers: [declared, { name: "other", ...entry }],
				});
				expect(rejected.error.code).toBe(-32602);
				expect(JSON.stringify(rejected)).not.toContain(secret);
			}
			if (method !== "session/new")
				expect(
					(await rpc(method, { ...setup, sessionId })).result,
				).toBeDefined();
		}
		const w = workers.get(sessionId)!;
		const done = rpc("session/prompt", {
			sessionId,
			prompt: [{ type: "text", text: "synthetic prompt" }],
		});
		await w.started.promise;
		const serverId = w.opened.at(-1)!.mcpServers[0].serverId;
		const { connectionId } = (await workerRequest(w, "mcp/connect", {
			serverId,
		})) as any;
		const ask = (method, extra = {}) =>
			workerRequest(w, "mcp/message", {
				connectionId,
				method,
				params: {},
				...extra,
			});
		await ask("initialize");
		await w.connection.client.notify("mcp/message", {
			connectionId,
			method: "notifications/initialized",
			toolCallId: "note-ref",
		});
		expect(await ask("tools/list")).toEqual({ tools: [{ name: "echo" }] });
		expect(
			await ask("tools/call", {
				params: { name: "echo", arguments: {} },
				toolCallId: "call-ref",
			}),
		).toEqual({ content: [{ type: "text", text: "answer" }] });
		const mcp = frames.filter((m) => m.method?.startsWith("mcp/"));
		expect(mcp[0].params.serverId).toBe(declared.serverId);
		expect(mcp.every((m) => m.params.sessionId === sessionId)).toBe(true);
		expect(mcp.at(-1).params.toolCallId).toBe("call-ref");
		send({
			method: "mcp/message",
			params: {
				connectionId: "peer",
				method: "notifications/tools/list_changed",
			},
		});
		const reverse = await rpc("mcp/message", {
			connectionId: "peer",
			method: "roots/list",
		});
		expect(reverse.result.roots.length).toBe(1);
		expect(w.received.map((m) => m.method)).toContain(
			"notifications/tools/list_changed",
		);
		w.finished.resolve();
		expect((await done).result.stopReason).toBe("end_turn");
		expect((await rpc("session/close", { sessionId })).result).toBeDefined();
		await waitFor(() =>
			expect(frames.some((m) => m.method === "mcp/disconnect")).toBe(true),
		);
		expect(printed.join("")).not.toContain(secret);
		noteResult({
			handroll: !!child,
			wire: "2 to 1",
			refused: 9,
			callbacks: mcp.map((m) => [
				m.params.method ?? m.method,
				m.params.toolCallId ?? null,
			]),
			reverse: w.received.map((m) => m.method),
			close: true,
		});
	} finally {
		ws?.close();
		child?.kill();
		await transport.close();
		listener.stop(true);
	}
}, 15000);
test("ordinary same-account reattach, notification first, then discovery", async () => {
	const a = await connectClient(),
		sessionId = await newSession(a);
	const { worker, installed, turn } = await runningTurn({ ...a, sessionId });
	const { connectionId } = (await workerRequest(worker, "mcp/connect", {
		serverId: installed[0].serverId,
	})) as any;
	const ask = (method) =>
		workerRequest(worker, "mcp/message", { connectionId, method, params: {} });
	const notify = (method) =>
		worker.connection.client.notify("mcp/message", { connectionId, method });
	await ask("initialize");
	await notify("notifications/initialized");
	await ask("tools/list");
	a.connection.close();
	await a.connection.closed;
	void turn.catch(() => {});
	const b = await connectClient({ clientId: "after" });
	await b.connection.agent.request("session/resume", {
		cwd: "/fixture",
		sessionId,
		mcpServers: [ACP_SERVER],
	});
	await notify("notifications/roots/list_changed");
	await ask("tools/list");
	const seen = b.traffic.map((m) => m.params.method ?? m.method);
	noteResult({
		reattach: seen,
		firstNotificationDelivered: seen.includes(
			"notifications/roots/list_changed",
		),
	});
	expect(seen).toContain("tools/list");
	worker.finished.resolve();
	await turn.catch(() => {});
	if (process.env.STRICT)
		expect(seen).toContain("notifications/roots/list_changed");
});
test("session-scoped close while another authorized attachment remains", async () => {
	const a = await connectClient(),
		sessionId = await newSession(a);
	const b = await connectClient({ clientId: "other-device" });
	await b.connection.agent.request("session/resume", {
		cwd: "/fixture",
		sessionId,
		mcpServers: [],
	});
	const run = await runningTurn({ ...a, sessionId });
	const { connectionId } = (await workerRequest(run.worker, "mcp/connect", {
		serverId: run.installed[0].serverId,
	})) as any;
	await workerRequest(run.worker, "mcp/message", {
		connectionId,
		method: "initialize",
		params: {},
	});
	run.worker.finished.resolve();
	await run.turn;
	await a.connection.agent.request("session/close", {
		sessionId,
		_meta: { "nori/releaseWhenUnattached": true },
	});
	const other = await runningTurn({ ...b, sessionId });
	const before = a.traffic.length;
	await workerRequest(other.worker, "mcp/message", {
		connectionId,
		method: "tools/list",
		params: {},
	}).catch(() => {});
	other.worker.finished.resolve();
	await other.turn;
	noteResult({
		afterDeferredClose: a.traffic
			.slice(before)
			.map((m) => m.params.method ?? m.method),
		disconnect: a.traffic.some((m) => m.method === "mcp/disconnect"),
	});
	if (process.env.STRICT)
		expect(
			a.traffic.slice(before).some((m) => m.params.method === "tools/list"),
		).toBe(false);
});
test("same server name with a rotated ID", async () => {
	const a = await connectClient(),
		sessionId = await newSession(a);
	await a.connection.agent.request("session/resume", {
		sessionId,
		cwd: "/fixture",
		mcpServers: [{ ...ACP_SERVER, serverId: "rotated" }],
	});
	const run = await runningTurn({ ...a, sessionId });
	noteResult({ afterRotation: run.installed.map((m) => m.name) });
	run.worker.finished.resolve();
	await run.turn;
	if (process.env.STRICT) expect(run.installed.length).toBe(1);
});
test("transcript distinction between callback payload and published tool update", async () => {
	const a = await connectClient();
	const sessionId = await newSession(a);
	const { worker, installed, turn } = await runningTurn({ ...a, sessionId });
	const { connectionId } = (await workerRequest(worker, "mcp/connect", {
		serverId: installed[0].serverId,
	})) as any;
	await workerRequest(worker, "mcp/message", {
		connectionId,
		method: "tools/call",
		params: {
			name: "synthetic_echo",
			arguments: { value: "callback-only-fixture" },
		},
	});
	await worker.connection.client.notify("session/update", {
		sessionId: "native-" + sessionId,
		update: {
			sessionUpdate: "tool_call",
			toolCallId: "publish",
			title: "echo",
			rawInput: { value: "visible-fixture" },
			status: "completed",
			content: [
				{
					type: "content",
					content: { type: "text", text: "visible-output-fixture" },
				},
			],
		},
	});
	worker.finished.resolve();
	await turn;
	const history = [];
	const viewer = client({ name: "synthetic-reader" })
		.onNotification("session/update", ({ params }) => history.push(params))
		.connect(middleman.agentFor({ ...identity, clientId: "reader" }));
	sockets.push(viewer);
	await viewer.agent.request("initialize", {
		protocolVersion: 1,
		clientCapabilities: {},
	});
	await viewer.agent.request("session/load", {
		sessionId,
		cwd: "/fixture",
		mcpServers: [],
	});
	const stored = (
		await Promise.all(
			(
				await readdir(directory, { recursive: true })
			).map((path) =>
				readFile(join(directory, String(path)), "utf8").catch(() => ""),
			),
		)
	).join("");
	const replay = JSON.stringify(history);
	for (const payload of [stored, replay]) {
		expect(payload).not.toContain("callback-only-fixture");
		expect(payload).toContain("visible-fixture");
		expect(payload).toContain("visible-output-fixture");
	}
	noteResult({ callbackInReplay: false, ordinaryToolUpdateInReplay: true });
});
test("two permitted prompt authors declare the T3 built-in server", async () => {
	const a = await connectClient();
	const mcpServers = [{ type: "acp", name: "t3-code", serverId: "t3-code" }];
	const sessionId = await newSession({ ...a, mcpServers });
	const first = await runningTurn({ ...a, sessionId });
	first.worker.finished.resolve();
	await first.turn;
	setAdminsCanPromptAllChats({ value: true });
	const b = await connectClient({
		clientId: "admin",
		principal: "admin-fixture",
		orgRoles: ["admin"],
	});
	await b.connection.agent.request("session/resume", {
		sessionId,
		cwd: "/fixture",
		mcpServers,
	});
	const run = await runningTurn({ ...b, sessionId });
	const { connectionId } = (await workerRequest(run.worker, "mcp/connect", {
		serverId: run.installed[0].serverId,
	})) as any;
	await workerRequest(run.worker, "mcp/message", {
		connectionId,
		method: "tools/list",
		params: {},
	});
	noteResult({
		promptBy: "second",
		firstSaw: a.traffic.map((m) => m.params.method ?? m.method),
		secondSaw: b.traffic.map((m) => m.params.method ?? m.method),
	});
	run.worker.finished.resolve();
	await run.turn;
});
