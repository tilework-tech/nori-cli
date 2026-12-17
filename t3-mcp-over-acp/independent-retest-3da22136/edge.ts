beforeEach(() => Object.assign(workerTraits, { roots: null, partial: false }));
const within = (reply) =>
	Promise.race([reply, Bun.sleep(250).then(() => "pending")]);
const rotate = (a, sessionId) =>
	reopen(a, sessionId, [{ ...ACP_SERVER, serverId: "new-id" }]);
const initLink = async (w, connectionId) => {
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
for (const action of ["disconnect", "rotate"])
	test("additional: held reverse roots/list on " + action, async () => {
		const gate = deferred<{ roots: { uri: string; name: string }[] }>();
		workerTraits.roots = gate.promise;
		const a = await connectClient(),
			sessionId = await newSession(a),
			w = workers.get(sessionId);
		const link = [...w.links.values()][0];
		await initLink(w, link);
		const id = a.traffic.find((t) => t.params.method === "initialize").params
			.connectionId;
		const reply = a.connection.agent
			.request("mcp/message", {
				connectionId: id,
				method: "roots/list",
				params: {},
			})
			.then(
				(r) => r.roots[0].name,
				(e) => "error " + e.code,
			);
		await waitFor(() =>
			expect(w.received.some((m) => m.method === "roots/list")).toBe(true),
		);
		if (action === "disconnect")
			await workerRequest(w, "mcp/disconnect", { connectionId: link });
		else await rotate(a, sessionId);
		const early = await within(reply);
		gate.resolve({ roots: [{ uri: "file:///synthetic", name: "late-root" }] });
		const final = await reply;
		record({
			reverse: action,
			early,
			final,
			requests: w.received.length,
			clientDisconnected: a.traffic.some((t) => t.method === "mcp/disconnect"),
		});
		expect(w.received).toHaveLength(1);
		expect(a.traffic.some((t) => t.method === "mcp/disconnect")).toBe(true);
		expect([early, final]).toEqual(["error -32000", "error -32000"]);
	});
test("additional: rotate while first client connection opens", async () => {
	const gate = deferred<{ connectionId: string }>();
	const a = await connectClient({ hold: gate.promise }),
		sessionId = await newSession(a),
		w = workers.get(sessionId);
	const link = [...w.links.values()][0];
	const reply = initLink(w, link).then(
		() => "success",
		(e) => "error " + e.code,
	);
	await waitFor(() => expect(a.traffic[0]?.params.serverId).toBe("srv-1"));
	await rotate(a, sessionId);
	const early = await within(reply);
	gate.resolve({ connectionId: "retired" });
	const final = await reply;
	if (final !== "success") await initLink(w, link);
	await list(w, link);
	const events = a.traffic.map((t) => [
		t.params.method ?? t.method,
		t.params.serverId ?? t.params.connectionId,
	]);
	record({ rotationDuringConnect: true, early, final, events });
	expect(
		events.filter(([m, id]) => m === "tools/list" && id === "retired"),
	).toHaveLength(0);
	expect(early).toBe("error -32000");
});
test("additional: re-declare after only shim exits", async () => {
	const a = await connectClient(),
		sessionId = await newSession(a),
		w = workers.get(sessionId);
	const connectionId = [...w.links.values()][0];
	await initLink(w, connectionId);
	await workerRequest(w, "mcp/disconnect", { connectionId });
	w.links.clear();
	const retired = await status(list(w, connectionId));
	expect(retired.code).toBe(-32002);
	workerTraits.appliesResumedServers = false;
	const result = await status(reopen(a, sessionId));
	record({
		afterLastDisconnect: result,
		retiredLinkCode: retired.code,
		opened: names(w),
		links: w.links.size,
	});
	expect(result.accepted).toBe(false);
});
test("additional: refused partial installation stops discovery", async () => {
	const owner = await connectClient(),
		sessionId = await newSession({ ...owner, mcpServers: [] });
	const a = await connectClient({ clientId: "other" }),
		w = workers.get(sessionId);
	workerTraits.partial = true;
	const result = await status(
		reopen(a, sessionId, [
			ACP_SERVER,
			{ ...ACP_SERVER, name: "second", serverId: "srv-2" },
		]),
	);
	expect(result.accepted).toBe(false);
	expect(result.code).toBe(-32603);
	expect(w.links.size).toBe(1);
	const link = [...w.links.values()][0];
	const discovery = await status(initLink(w, link).then(() => list(w, link)));
	record({
		partial: result,
		discovery,
		traffic: a.traffic.map((t) => t.params.method ?? t.method),
	});
	expect(a.traffic).toHaveLength(0);
	expect(discovery.accepted).toBe(false);
});
for (const mode of ["old", "silent"])
	test("additional: queued " + mode + " tells sender", async () => {
		workerTraits.tunnels = mode !== "old";
		workerTraits.silent = mode === "silent";
		const failures = [];
		const a = await connectClient({
			durable: true,
			update: (u) => {
				const f = u?._meta?.["nori/messageFailed"];
				if (f) failures.push(f);
			},
		});
		const sessionId = await newSession(a),
			id = crypto.randomUUID();
		const ack = await a.connection.agent.request("session/prompt", {
			sessionId,
			prompt: [{ type: "text", text: "synthetic" }],
			_meta: { "nori/clientMessageId": id },
		});
		await waitFor(() => expect(workers.has(sessionId)).toBe(true));
		const w = workers.get(sessionId);
		const ran = await Promise.race([
			w.started.promise.then(() => true),
			Bun.sleep(850).then(() => false),
		]);
		w.finished.resolve();
		record({
			mode,
			ack: ack._meta?.["nori/messageState"],
			ran,
			failures: failures.map((f) => ({
				matched: f.clientMessageId === id,
				error: f.error,
			})),
		});
		expect(ran).toBe(false);
		expect(ack._meta?.["nori/messageState"]).toBe("queued");
		expect(failures).toHaveLength(1);
		expect(failures[0].clientMessageId).toBe(id);
		expect(failures[0].error).toMatch(/MCP/);
	});
test("additional: release attachment before allocation", async () => {
	const a = await connectClient({ durable: true }),
		sessionId = await newSession(a);
	expect(acquisitions).toHaveLength(0);
	await a.connection.agent.request("session/close", {
		sessionId,
		_meta: { "nori/releaseWhenUnattached": true },
	});
	const b = await connectClient({ clientId: "survivor" });
	await reopen(b, sessionId, []);
	const w = workers.get(sessionId);
	const discovery = [];
	for (const link of w.links.values())
		discovery.push(await status(list(w, link)));
	record({
		releaseBeforeDial: true,
		opened: names(w),
		discovery,
		closedClientSaw: a.traffic.map((t) => t.params.method ?? t.method),
	});
	expect(a.traffic).toHaveLength(0);
	expect(discovery.some((r) => r.accepted)).toBe(false);
});
