// Appended to the pinned local middleman fixture by run.sh.
import { PendingPromptPersistence } from "@/persistence-operations-and-types/pending-prompt.js";
import { QueuedTaskPersistence } from "@/persistence-operations-and-types/queued-task.js";
import { ProjectRunPersistence } from "@/persistence-operations-and-types/project-run.js";
import { ProjectTranscriptLinkPersistence } from "@/persistence-operations-and-types/project-transcript-link.js";
import { VoiceCallAuditPersistence } from "@/persistence-operations-and-types/voice-call-audit.js";
const stores = [
	PendingPromptPersistence,
	QueuedTaskPersistence,
	ProjectRunPersistence,
	ProjectTranscriptLinkPersistence,
	VoiceCallAuditPersistence,
];
beforeEach(() => {
	for (const store of stores) store.getInstance().initialize();
	Object.assign(workerTraits, { fixed: false, silent: false });
});
afterEach(() => {
	for (const store of stores) store.resetInstance();
});
const record = (event) => process.stdout.write(JSON.stringify(event) + "\n");
const status = async (p) =>
	p.then(
		() => ({ accepted: true }),
		(e) => ({ accepted: false, code: e.code, message: e.message }),
	);
const reopen = (
	a,
	sessionId,
	mcpServers = [ACP_SERVER],
	method = "session/resume",
) =>
	a.connection.agent.request(method, {
		sessionId,
		cwd: "/fixture",
		mcpServers,
	});
const names = (w) =>
	w.opened.map((o) => [o.method, o.mcpServers.map((s) => s.name)]);
const list = (w, connectionId) =>
	workerRequest(w, "mcp/message", {
		connectionId,
		method: "tools/list",
		params: {},
	});
for (const mode of ["old", "silent", "fixed", "ignored addition"]) {
	test("capability " + mode, async () => {
		workerTraits.tunnels = mode !== "old";
		workerTraits.silent = mode === "silent";
		workerTraits.fixed = mode === "fixed";
		workerTraits.appliesResumedServers = false;
		const a = await connectClient();
		if (mode === "old" || mode === "silent") {
			const result = await status(newSession(a));
			const w = [...workers.values()][0];
			record({
				mode,
				result,
				opened: names(w),
				links: w.links.size,
				releases: releases.length,
			});
			expect(result.accepted).toBe(false);
			expect(result.code).toBe(-32603);
			expect(result.message).toMatch(/MCP/);
			return;
		}
		const sessionId = await newSession({ ...a, mcpServers: [] });
		const b = await connectClient({ clientId: "second" });
		const first = await status(reopen(b, sessionId));
		const retry = await status(reopen(b, sessionId));
		const w = workers.get(sessionId);
		record({
			mode,
			first,
			retry,
			opened: names(w),
			links: w.links.size,
			acquisitions: acquisitions.length,
		});
		expect(first.accepted).toBe(false);
		expect(first.code).toBe(-32603);
		expect(first.message).toMatch(/MCP/);
		expect(retry.accepted).toBe(false);
		expect(retry.code).toBe(-32603);
		expect(retry.message).toMatch(/MCP/);
	});
}
for (const action of ["transport", "disconnect", "rotate", "close"]) {
	test("held tool request on " + action, async () => {
		const pending = deferred<any>();
		const a = await connectClient({
			answer: (r) =>
				r.params.method === "tools/call"
					? pending.promise
					: {
							protocolVersion: "2025-06-18",
							capabilities: {},
							serverInfo: { name: "local", version: "1" },
						},
		});
		const sessionId = await newSession(a),
			w = workers.get(sessionId);
		const b = await connectClient({ clientId: "keep" });
		await reopen(b, sessionId, []);
		const connectionId = [...w.links.values()][0];
		await workerRequest(w, "mcp/message", {
			connectionId,
			method: "initialize",
			params: {},
		});
		await w.connection.client.notify("mcp/message", {
			connectionId,
			method: "notifications/initialized",
		});
		const request = workerRequest(w, "mcp/message", {
			connectionId,
			method: "tools/call",
			params: { name: "synthetic_echo", arguments: {} },
		}).then(
			(r) => r.content?.[0]?.text,
			(e) => "error " + e.code,
		);
		const count = () =>
			a.traffic.filter((m) => m.params.method === "tools/call").length;
		await waitFor(() => expect(count()).toBe(1));
		if (action === "transport") {
			a.connection.close();
			await a.connection.closed;
		}
		if (action === "disconnect")
			await workerRequest(w, "mcp/disconnect", { connectionId });
		if (action === "rotate")
			await reopen(a, sessionId, [{ ...ACP_SERVER, serverId: "new-id" }]);
		if (action === "close")
			await a.connection.agent.request("session/close", {
				sessionId,
				_meta: { "nori/releaseWhenUnattached": true },
			});
		const at250ms = await Promise.race([
			request,
			Bun.sleep(250).then(() => "pending"),
		]);
		pending.resolve({ content: [{ type: "text", text: "late-result" }] });
		const final = await request;
		record({
			action,
			at250ms,
			final,
			calls: count(),
			disconnect: a.traffic.some((t) => t.method === "mcp/disconnect"),
		});
		expect(count()).toBe(1);
		expect(at250ms).toMatch(/^error/);
	});
}
for (const mode of ["supported", "old", "close-before-dial"]) {
	test("pre-worker " + mode, async () => {
		workerTraits.tunnels = mode !== "old";
		const a = await connectClient({ durable: true });
		const sessionId = await newSession(a);
		expect(acquisitions).toHaveLength(0);
		if (mode === "close-before-dial") {
			await a.connection.agent.request("session/close", { sessionId });
			const b = await connectClient({ clientId: "other" });
			await reopen(b, sessionId, []);
			const w = workers.get(sessionId);
			for (const link of w.links.values()) await list(w, link).catch(() => {});
			record({
				queue: mode,
				opened: names(w),
				closedClientSaw: a.traffic.map((t) => t.params.method ?? t.method),
			});
			expect(a.traffic).toHaveLength(0);
			return;
		}
		const queued = a.connection.agent.request("session/prompt", {
			sessionId,
			prompt: [{ type: "text", text: "use the synthetic tool" }],
			_meta: { "nori/clientMessageId": crypto.randomUUID() },
		});
		const result = status(queued);
		await waitFor(() => expect(workers.has(sessionId)).toBe(true));
		const w = workers.get(sessionId);
		const delivered = await Promise.race([
			w.started.promise.then(() => true),
			Bun.sleep(600).then(() => false),
		]);
		if (delivered) for (const link of w.links.values()) await list(w, link);
		w.finished.resolve();
		record({
			queue: mode,
			delivered,
			opened: names(w),
			response: await result,
			traffic: a.traffic.map((t) => t.params.method ?? t.method),
		});
		if (mode === "old") expect(delivered).toBe(false);
		else
			expect(a.traffic.some((m) => m.params.method === "tools/list")).toBe(
				true,
			);
	});
}
test("fresh worker after release receives changed declarations", async () => {
	const a = await connectClient(),
		sessionId = await newSession(a);
	await a.connection.agent.request("session/close", { sessionId });
	const b = await connectClient({ clientId: "restored" });
	await reopen(
		b,
		sessionId,
		[{ ...ACP_SERVER, name: "changed", serverId: "next" }],
		"session/load",
	);
	const w = workers.get(sessionId);
	for (const link of w.links.values()) await list(w, link);
	const ids = b.traffic
		.filter((m) => m.method === "mcp/connect")
		.map((m) => m.params.serverId);
	record({ restore: names(w), ids, acquisitions: acquisitions.length });
	expect(ids).toEqual(["next"]);
});
test("both transport secrets stay out of logs, stored events and replay", async () => {
	const a = await connectClient(),
		sessionId = await newSession(a);
	let refused = 0;
	for (const method of ["session/new", "session/load", "session/resume"]) {
		for (const entry of [
			{
				command: "fixture",
				args: [],
				env: [{ name: "CANARY", value: SECRET_ENV }],
			},
			...["http", "sse"].map((type) => ({
				type,
				url: "https://fixture.invalid",
				headers: [{ name: "Authorization", value: SECRET_HEADER }],
			})),
		]) {
			const err = await errorOf(
				a.connection.agent.request(method, {
					cwd: "/fixture",
					...(method === "session/new" ? {} : { sessionId }),
					mcpServers: [ACP_SERVER, { name: "other", ...entry }],
				}),
			);
			expect(err.code).toBe(-32602);
			for (const value of [SECRET_ENV, SECRET_HEADER])
				expect(JSON.stringify(err) + err.message).not.toContain(value);
			refused++;
		}
	}
	const run = await runningTurn({ ...a, sessionId });
	run.worker.finished.resolve();
	await run.turn;
	const replay = [];
	const viewer = client({ name: "readback" })
		.onNotification("session/update", ({ params }) => replay.push(params))
		.connect(middleman.agentFor({ ...identity, clientId: "replay" }));
	sockets.push(viewer);
	await viewer.agent.request("initialize", {
		protocolVersion: 1,
		clientCapabilities: {},
	});
	await reopen({ connection: viewer }, sessionId, [], "session/load");
	const stored = (
		await Promise.all(
			(
				await readdir(directory, { recursive: true })
			).map((path) => readFile(join(directory, path), "utf8").catch(() => "")),
		)
	).join("");
	expect(stored).toContain("synthetic reply");
	expect(JSON.stringify(replay)).toContain("synthetic reply");
	expect(printed.length).toBeGreaterThan(0);
	for (const sample of [stored, JSON.stringify(replay), printed.join("")])
		for (const value of [SECRET_ENV, SECRET_HEADER])
			expect(sample).not.toContain(value);
	record({
		refused,
		checked: ["errors", "console", "transcript", "replay"],
		sentinels: ["stdio env", "http/sse header"],
		leaks: 0,
	});
});
test("supplied attribution and rotated ID across both directions", async () => {
	const a = await connectClient(),
		sessionId = await newSession(a),
		w = workers.get(sessionId);
	const connectionId = [...w.links.values()][0];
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
	});
	await reopen(a, sessionId, [{ ...ACP_SERVER, serverId: "rotated" }]);
	await w.connection.client.notify("mcp/message", {
		connectionId,
		method: "notifications/roots/list_changed",
		toolCallId: "worker-note",
	});
	await ask("tools/list", { toolCallId: "worker-request" });
	const target = a.traffic.at(-1).params.connectionId;
	await a.connection.agent.notify("mcp/message", {
		connectionId: target,
		method: "notifications/tools/list_changed",
		toolCallId: "client-note",
	});
	await a.connection.agent.request("mcp/message", {
		connectionId: target,
		method: "roots/list",
		toolCallId: "client-request",
	});
	const ids = a.traffic
		.filter((m) => m.method === "mcp/connect")
		.map((m) => m.params.serverId);
	const down = a.traffic
		.filter((m) => m.params.toolCallId)
		.map((m) => m.params.toolCallId);
	const up = w.received.map((m) => [m.method, m.params.toolCallId ?? null]);
	record({ ids, down, up });
	expect(ids).toEqual(["srv-1", "rotated"]);
	expect(down).toEqual(["worker-note", "worker-request"]);
	expect(up).toEqual([
		["notifications/tools/list_changed", "client-note"],
		["roots/list", "client-request"],
	]);
});
