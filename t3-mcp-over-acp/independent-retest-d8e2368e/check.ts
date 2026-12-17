// Appended to the archived SDK peer and stream taps by check.sh.
const handshake = {
	protocolVersion: "2025-06-18",
	capabilities: { tools: {} },
	serverInfo: { name: "fixture", version: "1" },
};
const invoke = (w, connectionId, marker) =>
	workerRequest(w, "mcp/message", {
		connectionId,
		method: "tools/call",
		params: { name: "synthetic_echo", arguments: { marker } },
	});
const operations = (side) =>
	messages(side).filter(
		(m) =>
			m.id != null &&
			m.method === "mcp/message" &&
			["tools/list", "tools/call"].includes(m.params.method),
	);
const seen = () =>
	["toPeer", "toPeer-keeper"].map((side) =>
		operations(side).map(
			(m) => m.params.params.arguments?.marker ?? m.params.method,
		),
	);
const terminals = () =>
	operations("fromWorker").map((m) => responses("toWorker", m.id));
const closePeer = (peer, sessionId) =>
	peer.connection.agent.request("session/close", {
		sessionId,
		_meta: { "nori/releaseWhenUnattached": true },
	});
const syncWorker = async (w) => {
	const barrier = await workerRequest(w, "mcp/connect", {
		serverId: [...w.links.keys()][0],
	});
	await workerRequest(w, "mcp/disconnect", {
		connectionId: barrier.connectionId,
	});
};
const disconnected = (a) =>
	a.traffic
		.filter((t) => t.method === "mcp/disconnect")
		.map((t) => t.params.connectionId);

for (const phase of ["connect", "replay"]) {
	for (const action of ["take", "take-close", "close-take", "rotate"]) {
		test(phase + " / " + action, async () => {
			const gate = deferred();
			let initializations = 0;
			const a = await connectClient(
				phase === "connect"
					? { hold: gate.promise, delayAt: 2 }
					: {
							answer: (r) => {
								if (r.params.method !== "initialize")
									throw Error("unexpected delivery");
								return ++initializations === 1 ? handshake : gate.promise;
							},
						},
			);
			const sessionId = await newSession(a);
			const w = workers.get(sessionId);
			const link = [...w.links.values()][0];
			await init(w, link);
			const b = await connectClient({ clientId: "keeper" });
			await attach(b, sessionId, []);
			const current = { ...ACP_SERVER, serverId: "second" };
			await attach(a, sessionId, [current]);
			const pending = [outcome(listTools(w, link))];
			const held = () =>
				phase === "connect"
					? messages("toPeer").filter((m) => m.method === "mcp/connect")
					: requests("toPeer", "initialize");
			await waitFor(() => expect(held()).toHaveLength(2));
			const heldId = held()[1].id;
			pending.push(outcome(invoke(w, link, "old")));
			await syncWorker(w);
			expect(operations("fromWorker")).toHaveLength(2);
			expect(terminals()).toEqual([[], []]);
			expect(seen()).toEqual([[], []]);
			expect(responses("fromPeer", heldId)).toEqual([]);
			if (action === "close-take") await closePeer(a, sessionId);
			await attach(b, sessionId, [
				action === "rotate" ? { ...current, serverId: "third" } : current,
			]);
			if (action === "take-close") await closePeer(a, sessionId);
			await Bun.sleep(250);
			const early = terminals(),
				beforeFresh = seen();
			gate.resolve(
				phase === "connect" ? { connectionId: "retired" } : handshake,
			);
			const outcomes = await Promise.all(pending);
			await waitFor(() =>
				expect(responses("fromPeer", heldId)).toEqual(["ok"]),
			);
			await syncWorker(w);
			const afterLate = seen();
			const fresh = await invoke(w, link, "fresh");
			expect(fresh.content[0].text).toContain('"marker":"fresh"');
			await listTools(w, link);
			await syncWorker(w);
			await Bun.sleep(100);
			const final = terminals(),
				deliveries = seen();
			const retired =
				phase === "connect" ? "retired" : held()[1].params.connectionId;
			const disconnects = disconnected(a);
			const ids = operations("fromWorker").map((m) => m.id);
			const late = responses("fromPeer", heldId);
			show({
				phase,
				action,
				early,
				beforeFresh,
				outcomes,
				afterLate,
				late,
				ids,
				final,
				deliveries,
				retired,
				disconnects,
			});
			expect(new Set(ids).size).toBe(4);
			expect(early).toEqual([[-32000], [-32000]]);
			expect(outcomes).toEqual([-32000, -32000]);
			expect(beforeFresh).toEqual([[], []]);
			expect(afterLate).toEqual([[], []]);
			expect(final).toEqual([[-32000], [-32000], ["ok"], ["ok"]]);
			expect(deliveries).toEqual([[], ["fresh", "tools/list"]]);
			expect(disconnects).toEqual(["client-conn-1", retired]);
		});
	}
}

for (const close of [false, true]) {
	test("established duplex takeover, close=" + close, async () => {
		const forward = deferred(),
			reverse = deferred();
		workerTraits.roots = reverse.promise;
		const a = await connectClient({
			answer: (r) =>
				r.params.method === "tools/call" ? forward.promise : handshake,
		});
		const sessionId = await newSession(a);
		const w = workers.get(sessionId),
			link = [...w.links.values()][0];
		const b = await connectClient({ clientId: "keeper" });
		await attach(b, sessionId, []);
		await init(w, link);
		const connectionId = requests("toPeer", "initialize")[0].params
			.connectionId;
		const f = outcome(invoke(w, link, "in-flight"));
		const r = outcome(
			a.connection.agent.request("mcp/message", {
				connectionId,
				method: "roots/list",
				params: {},
			}),
		);
		await waitFor(() =>
			expect([seen(), requests("toWorker", "roots/list").length]).toEqual([
				[["in-flight"], []],
				1,
			]),
		);
		const rid = requests("fromPeer", "roots/list")[0].id;
		const replies = () => [terminals()[0], responses("toPeer", rid)];
		await attach(b, sessionId, [ACP_SERVER]);
		if (close) await closePeer(a, sessionId);
		await Bun.sleep(250);
		const early = replies();
		forward.resolve({ content: [{ type: "text", text: "late" }] });
		reverse.resolve({ roots: [] });
		const outcomes = await Promise.all([f, r]);
		await invoke(w, link, "fresh");
		await syncWorker(w);
		await Bun.sleep(100);
		const late = [
			responses("fromPeer", operations("toPeer")[0].id),
			responses("fromWorker", requests("toWorker", "roots/list")[0].id),
		];
		const final = replies(),
			deliveries = seen(),
			fresh = terminals()[1];
		const reverseCount = requests("toWorker", "roots/list").length;
		show({
			phase: "duplex",
			close,
			early,
			outcomes,
			late,
			final,
			deliveries,
			fresh,
			reverseCount,
			disconnects: disconnected(a),
		});
		expect(late).toEqual([["ok"], ["ok"]]);
		expect(early).toEqual([[-32000], [-32000]]);
		expect(final).toEqual(early);
		expect(deliveries).toEqual([["in-flight"], ["fresh"]]);
		expect(reverseCount).toBe(1);
		expect(fresh).toEqual(["ok"]);
		expect(disconnected(a)).toEqual([connectionId]);
	});
}

// Public routing methods only. This explicitly controls the JS scheduling
// boundary and makes no assumption about scheduling on separate sockets.
import { McpOverAcpHub } from "@/nori-acp-middleman/proxy/mcp-over-acp.js";
for (const timing of ["cold", "cold-yield", "warm", "same-holder"]) {
	test("hub pre-dispatch / " + timing, async () => {
		const hub = new McpOverAcpHub();
		const sessionId = "fixture";
		const deliveries = [[], []];
		const peer = (i) => ({
			identity: { principal: "synthetic", clientId: "device-" + i },
			transport: {
				signal: new AbortController().signal,
				client: {
					notify: async () => {},
					request: async (method, p) => {
						if (method === "mcp/connect")
							return { connectionId: p.serverId + "-" + i };
						if (method === "mcp/disconnect") return {};
						if (p.method === "initialize") return handshake;
						deliveries[i].push(p.params.arguments.marker);
						return { content: [{ type: "text", text: "ok" }] };
					},
				},
			},
		});
		const a = peer(0),
			b = peer(1);
		const stage = (connection, serverId) =>
			hub.stage({
				sessionId,
				connection,
				servers: [{ name: "synthetic-tools", serverId }],
			});
		try {
			stage(a, "first");
			const routing = hub.routingFor({ sessionId, upstream: {} });
			const { connectionId } = await routing.request({
				method: "mcp/connect",
				params: { serverId: routing.servers()[0].serverId },
			});
			const send = (method, params) =>
				routing.request({
					method: "mcp/message",
					params: { method, connectionId, params },
				});
			await send("initialize", {
				protocolVersion: "2025-06-18",
				capabilities: {},
				clientInfo: { name: "fixture", version: "1" },
			});
			routing.notify({
				method: "mcp/message",
				params: {
					method: "notifications/initialized",
					connectionId,
				},
			});
			await Bun.sleep(5);
			const id = timing === "warm" ? "first" : "second";
			if (timing !== "warm") stage(a, id);
			const call = (marker) =>
				outcome(
					send("tools/call", { name: "synthetic_echo", arguments: { marker } }),
				);
			const pending = call("old");
			if (timing === "cold-yield") await Promise.resolve();
			const same = timing === "same-holder";
			stage(same ? a : b, id);
			const old = await pending,
				fresh = await call("fresh");
			show({ phase: "hub", timing, old, fresh, deliveries });
			expect({ old, fresh, deliveries }).toEqual(
				same
					? { old: "ok", fresh: "ok", deliveries: [["old", "fresh"], []] }
					: { old: -32000, fresh: "ok", deliveries: [[], ["fresh"]] },
			);
		} finally {
			hub.forget({ sessionId });
			hub.stop();
		}
	});
}
