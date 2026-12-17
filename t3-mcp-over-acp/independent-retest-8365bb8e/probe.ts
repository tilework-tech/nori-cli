const frames = [];
const tap = (side) =>
	new TransformStream({
		transform(message, sink) {
			frames.push({ side, message });
			sink.enqueue(message);
		},
	});
const observedAgent = (identity) => {
	const tag = identity.clientId === "keeper" ? "-keeper" : "";
	const inbound = tap("fromPeer" + tag),
		outbound = tap("toPeer" + tag);
	sockets.push(
		middleman
			.agentFor(identity)
			.connect({ readable: inbound.readable, writable: outbound.writable }),
	);
	return { readable: outbound.readable, writable: inbound.writable };
};
beforeEach(() => {
	frames.length = 0;
	workerTraits.exitFirst = false;
});
const show = (row) => process.stdout.write(JSON.stringify(row) + "\n");
const outcome = (p) =>
	p.then(
		() => "ok",
		(e) => e.code ?? e.message,
	);
const attach = (a, sessionId, mcpServers) =>
	a.connection.agent.request("session/resume", {
		sessionId,
		cwd: "/fixture",
		mcpServers,
	});
const pair = [ACP_SERVER, { ...ACP_SERVER, name: "second", serverId: "srv-2" }];
const start = async () => {
	const owner = await connectClient();
	const sessionId = await newSession({ ...owner, mcpServers: [] });
	const a = await connectClient({ clientId: "second" });
	return { a, sessionId, w: workers.get(sessionId) };
};
const messages = (side) =>
	frames.filter((f) => f.side === side).map((f) => f.message);
const requests = (side, inner) =>
	messages(side).filter(
		(m) =>
			m.method === "mcp/message" && m.params.method === inner && m.id != null,
	);
const responses = (side, id) =>
	messages(side)
		.filter((m) => m.method == null && m.id === id)
		.map((m) => m.error?.code ?? "ok");
const listTools = (w, connectionId) =>
	workerRequest(w, "mcp/message", {
		connectionId,
		method: "tools/list",
		params: {},
	});
const init = async (w, connectionId) => {
	await workerRequest(w, "mcp/message", {
		connectionId,
		method: "initialize",
		params: {
			protocolVersion: "2025-06-18",
			capabilities: { roots: {} },
			clientInfo: { name: "fixture", version: "1" },
		},
	});
	await w.connection.client.notify("mcp/message", {
		connectionId,
		method: "notifications/initialized",
	});
};
for (const restart of [false, true])
	test("retry only A after partial refusal, restart=" + restart, async () => {
		const { a, sessionId, w } = await start();
		workerTraits.partial = true;
		const refused = await outcome(attach(a, sessionId, pair));
		expect(refused).toBe(-32603);
		expect(w.links.size).toBe(1);

		workerTraits.partial = false;
		workerTraits.appliesResumedServers = restart;
		if (restart) w.links.clear();
		const retry = await outcome(attach(a, sessionId, [ACP_SERVER]));
		const link = [...w.links.values()][0];
		const discovery = await outcome(
			init(w, link).then(() => listTools(w, link)),
		);
		show({
			probe: "retry A",
			restart,
			refused,
			retry,
			discovery,
			workerConnects: messages("fromWorker").filter(
				(m) => m.method === "mcp/connect",
			).length,
			clientTraffic: a.traffic.map((t) => t.params.method ?? t.method),
		});
		expect(
			messages("fromWorker").filter((m) => m.method === "mcp/connect"),
		).toHaveLength(restart ? 2 : 1);
		expect([retry, discovery]).toEqual(
			restart ? ["ok", "ok"] : [-32603, -32002],
		);
	});
test("A exits before B starts", async () => {
	const { a, sessionId, w } = await start();
	workerTraits.exitFirst = true;
	const setup = await outcome(attach(a, sessionId, pair));
	const changes = messages("fromWorker")
		.filter((m) => ["mcp/connect", "mcp/disconnect"].includes(m.method))
		.map((m) => m.method);
	show({ probe: "A exits before B", setup, changes, live: w.links.size });
	expect(changes).toEqual(["mcp/connect", "mcp/disconnect", "mcp/connect"]);
	expect(setup).toBe(-32603);
});
for (const action of ["disconnect", "rotate", "close"])
	test("simultaneous held calls on " + action, async () => {
		const forward = deferred(),
			reverse = deferred();
		workerTraits.roots = reverse.promise;
		const a = await connectClient({
			answer: (r) =>
				r.params.method === "tools/call"
					? forward.promise
					: {
							protocolVersion: "2025-06-18",
							capabilities: { tools: {} },
							serverInfo: { name: "fixture", version: "1" },
						},
		});
		const sessionId = await newSession(a),
			w = workers.get(sessionId);
		const keeper = await connectClient({ clientId: "keeper" });
		await attach(keeper, sessionId, []);
		const link = [...w.links.values()][0];
		await init(w, link);
		const id = a.traffic.find((t) => t.params.method === "initialize").params
			.connectionId;
		const f = outcome(
			workerRequest(w, "mcp/message", {
				connectionId: link,
				method: "tools/call",
				params: { name: "synthetic_echo", arguments: {} },
			}),
		);
		const r = outcome(
			a.connection.agent.request("mcp/message", {
				connectionId: id,
				method: "roots/list",
				params: {},
			}),
		);
		await waitFor(() =>
			expect([
				requests("toWorker", "roots/list").length,
				requests("toPeer", "tools/call").length,
			]).toEqual([1, 1]),
		);
		const fid = requests("fromWorker", "tools/call")[0].id,
			rid = requests("fromPeer", "roots/list")[0].id;
		if (action === "disconnect")
			await workerRequest(w, "mcp/disconnect", { connectionId: link });
		if (action === "rotate")
			await attach(a, sessionId, [{ ...ACP_SERVER, serverId: "rotated" }]);
		if (action === "close")
			await a.connection.agent.request("session/close", {
				sessionId,
				_meta: { "nori/releaseWhenUnattached": true },
			});
		const replies = () => [
			responses("toWorker", fid),
			responses("toPeer", rid),
		];
		await Bun.sleep(250);
		const early = replies();
		forward.resolve({ content: [{ type: "text", text: "late" }] });
		reverse.resolve({ roots: [{ name: "late", uri: "file:///synthetic" }] });
		const outcomes = await Promise.all([f, r]);
		await Bun.sleep(120);
		const final = replies();
		const deliveries = [
			requests("toPeer", "tools/call").length,
			requests("toWorker", "roots/list").length,
		];
		const lateAnswers = [
			responses("fromPeer", requests("toPeer", "tools/call")[0].id),
			responses("fromWorker", requests("toWorker", "roots/list")[0].id),
		];
		show({
			probe: "duplex",
			action,
			early,
			lateAnswers,
			final,
			outcomes,
			deliveries,
		});
		expect(deliveries).toEqual([1, 1]);
		expect(lateAnswers).toEqual([["ok"], ["ok"]]);
		expect(early).toEqual([[-32000], [-32000]]);
		expect(final).toEqual(early);
	});
for (const action of ["disconnect", "rotate"])
	test("two outstanding lists on " + action, async () => {
		const gate = deferred();
		const a = await connectClient({ hold: gate.promise, delayAt: 2 });
		const sessionId = await newSession(a),
			w = workers.get(sessionId);
		const link = [...w.links.values()][0];
		await init(w, link);
		await attach(a, sessionId, [{ ...ACP_SERVER, serverId: "second" }]);
		const one = outcome(listTools(w, link));
		await waitFor(() =>
			expect(a.traffic.some((t) => t.params.serverId === "second")).toBe(true),
		);
		const two = outcome(listTools(w, link));
		await waitFor(() =>
			expect(requests("fromWorker", "tools/list").length).toBe(2),
		);
		// Allow the broker to consume both frames before a rotation on another stream.
		await Bun.sleep(100);
		expect(requests("toPeer", "tools/list")).toHaveLength(0);
		expect(
			messages("toPeer").filter((m) => m.method === "mcp/connect"),
		).toHaveLength(2);
		if (action === "disconnect")
			await workerRequest(w, "mcp/disconnect", { connectionId: link });
		else await attach(a, sessionId, [{ ...ACP_SERVER, serverId: "third" }]);
		const replies = () =>
			requests("fromWorker", "tools/list").map((m) =>
				responses("toWorker", m.id),
			);
		await Bun.sleep(250);
		const early = replies();
		gate.resolve({ connectionId: "retired" });
		const outcomes = await Promise.all([one, two]);
		await Bun.sleep(120);
		const final = replies();
		const traffic = a.traffic.map((t) => [
			t.params.method ?? t.method,
			t.params.serverId ?? t.params.connectionId,
		]);
		show({ probe: "queued list", action, early, final, outcomes, traffic });
		expect(early).toEqual([[-32000], [-32000]]);
		expect(final).toEqual(early);
		expect(requests("toPeer", "tools/list")).toHaveLength(0);
	});
