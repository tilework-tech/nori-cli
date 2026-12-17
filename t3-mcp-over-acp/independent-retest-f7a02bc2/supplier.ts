// Appended to the pinned suite's fixture by run.sh, in a scratch directory.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { writeFileSync } from "node:fs";
import {
	createRemoteTransport,
	serveRemoteTransport,
} from "@/nori-acp-middleman/transport/index.js";
const noteResult = (data: object) =>
	process.stdout.write(JSON.stringify(data) + "\n");

const key = "nori/forwardClientMcp";
for (const [flag, clientKey] of [
	[undefined, false],
	["1", false],
	["0", false],
	["0", true],
] as const) {
	test("supplier choice via " +
		process.env.MODE +
		" / env " +
		flag +
		" / client " +
		clientKey, async () => {
		const previous = process.env.MODE === "previous";
		const enabled = clientKey || flag === "1";
		const transport = createRemoteTransport({
			enabled: async () => true,
			authenticate: async ({ token }) =>
				token === "fixture" ? identity : null,
			agentFor: (person) => middleman.agentFor(person),
		});
		const receiveFrame = transport.websocket.message;
		let active: Parameters<typeof receiveFrame>[0] | undefined;
		const incoming = [];
		transport.websocket.message = (socket, data) => {
			active = socket;
			incoming.push(JSON.parse(String(data)));
			return receiveFrame(socket, data);
		};
		const listener = serveRemoteTransport({ transport, port: 0 });
		const url = "http://127.0.0.1:" + listener.port + "/acp";
		const frames: any[] = [];
		const binary = process.env.PEER;
		if (!binary) throw Error("missing connector");
		writeFileSync(
			join(process.env.HOME!, ".nori-config.json"),
			JSON.stringify({
				auth: { idToken: "fixture", idTokenExpiresAt: 4102444800000 },
			}),
		);
		const launch = (value: string | undefined) =>
			spawn(binary, ["acp", "--type", "cloud", "--org", url.slice(0, -4)], {
				env: {
					HOME: process.env.HOME,
					PATH: process.env.PATH,
					NORI_CLOUD_TRANSPORT: "acp",
					...(value ? { NORI_CLOUD_FORWARD_MCP: value } : {}),
				},
			});
		let child = launch(flag);
		const send = (m: object) => {
			const line = JSON.stringify({ jsonrpc: "2.0", ...m });
			child.stdin.write(line + "\n");
		};
		let id = 1073741824;
		const rpc = async (method: string, params: object) => {
			const rid = id++;
			send({ method, params, id: rid });
			await waitFor(() => expect(frames.some((m) => m.id === rid)).toBe(true));
			return frames.find((m) => m.id === rid);
		};
		const declared = { name: "t3-code", type: "acp", serverId: "t3-code" };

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
			createInterface({ input: child.stdout }).on("line", receive);
			const info = { name: "synthetic", version: "0.1.16" };
			const init = await rpc("initialize", {
				protocolVersion: 2,
				info,
				clientInfo: info,
				capabilities: {},
				clientCapabilities: {},
				...(clientKey ? { _meta: { [key]: true } } : {}),
			});
			expect(init.result.protocolVersion).toBe(1);

			expect(init.result.agentCapabilities.mcpCapabilities.acp).toBe(enabled);
			expect(init.result._meta?.[key] === true).toBe(enabled);
			const stdio = {
				name: "local",
				command: "/fixture/inert",
				args: [],
				env: [{ name: "MARK", value: SECRET_ENV }],
			};
			const remote = ["http", "sse"].map((type) => ({
				name: type,
				type,
				url: "https://example.invalid",
				headers: [{ name: "MARK", value: SECRET_HEADER }],
			}));
			const offered = enabled ? declared : { ...stdio, name: "t3-code" };
			const setup = {
				cwd: "/fixture",
				mcpServers: [offered, stdio, ...remote],
			};
			if (flag === "1" || flag === undefined) {
				const empty = await rpc("session/new", {
					cwd: "/fixture",
					mcpServers: [],
				});
				expect(empty.result?.sessionId).toBeDefined();
				const sessionId = empty.result.sessionId;
				const rows = [];
				for (const list of [
					[stdio],
					[remote[0]],
					[remote[1]],
					[{ type: "other", name: "inert" }],
					[stdio, ...remote],
				]) {
					const outcomes = [];
					for (const method of ["new", "load", "resume"]) {
						const before = acquisitions.length;
						const reply = await rpc("session/" + method, {
							cwd: "/fixture",
							mcpServers: list,
							...(method === "new" ? {} : { sessionId }),
						});
						if (enabled && !previous) {
							expect(reply.error?.code).toBe(-32602);
							expect(reply.error.message).toContain('type "acp"');
							expect(reply.error.message).toContain("NORI_CLOUD_FORWARD_MCP");
							expect(reply.error.message).toContain(
								String(list.length) + " MCP",
							);
							expect(acquisitions.length).toBe(before);
						} else {
							expect(reply.result).toBeDefined();
							if (method === "new")
								await rpc("session/close", {
									sessionId: reply.result.sessionId,
								});
						}
						outcomes.push(reply.error?.code ?? "ok");
					}
					rows.push({
						list: list.map((item) => item.type ?? "stdio"),
						outcomes,
					});
				}
				expect(frames.filter((f) => f.method?.startsWith("mcp/"))).toHaveLength(
					0,
				);
				noteResult({
					peer: process.env.MODE,
					enabled,
					emptyAccepted: true,
					methods: ["new", "load", "resume"],
					rows,
					callbacks: 0,
				});
				expect(
					(await rpc("session/close", { sessionId })).result,
				).toBeDefined();
			}
			const setupStart = frames.length;
			const created = await rpc("session/new", setup);
			expect(created.result?.sessionId).toBeDefined();
			const { sessionId } = created.result;
			const replies = [created];
			for (const method of ["session/load", "session/resume"]) {
				const reply = await rpc(method, { ...setup, sessionId });
				expect(reply.result).toBeDefined();
				replies.push(reply);
			}
			const lastSetup = incoming
				.filter((m) => m.method === "session/resume")
				.at(-1);
			const expectedList = previous
				? setup.mcpServers
				: [
						enabled ? declared : { type: "stdio" },
						{ type: "stdio" },
						{ type: "http" },
						{ type: "sse" },
					];
			expect(lastSetup.params.mcpServers).toEqual(expectedList);
			const beforeDrop = incoming.length;
			if (!active) throw Error("missing broker socket");
			active.terminate();
			await waitFor(() =>
				expect(
					frames.some(
						(f) =>
							f.params?.sessionId === sessionId &&
							f.params.update?._meta?.nori?.connection?.status === "connected",
					),
				).toBe(true),
			);
			const resumes = incoming
				.slice(beforeDrop)
				.filter((m) => m.method === "session/resume");
			expect(resumes).toHaveLength(1);
			expect(resumes[0].params.mcpServers).toEqual(expectedList);
			expect(resumes[0].params.sessionId).toBe(sessionId);
			const w = workers.get(sessionId)!;
			const count = w.opened.at(-1)!.mcpServers.length;
			expect(count).toBe(enabled ? 1 : 0);
			const shared = flag === "1";
			let participant: Awaited<ReturnType<typeof connectClient>> | undefined;
			if (shared) {
				setAdminsCanPromptAllChats({ value: true });
				participant = await connectClient({
					clientId: "other",
					principal: "other-uid",
					orgRoles: ["admin"],
					forward: false,
				});
				await participant.connection.agent.request("session/resume", {
					sessionId,
					cwd: "/fixture",
					mcpServers: [],
				});
			}
			const done = participant
				? prompt({ connection: participant.connection, sessionId }).then(
						(result) => ({ result }),
					)
				: rpc("session/prompt", {
						sessionId,
						prompt: [{ type: "text", text: "synthetic prompt" }],
					});
			await w.started.promise;
			if (enabled) {
				const server = w.opened.at(-1)!.mcpServers[0];
				expect(server.name).toBe("t3-code");
				const connectionId = w.links.get(server.serverId);
				const ask = (method: string, params = {}) =>
					workerRequest(w, "mcp/message", { connectionId, method, params });
				await ask("initialize");
				await w.connection.client.notify("mcp/message", {
					connectionId,
					method: "notifications/initialized",
				});
				expect(await ask("tools/list")).toEqual({ tools: [{ name: "echo" }] });
				expect(
					await ask("tools/call", { name: "echo", arguments: {} }),
				).toEqual({ content: [{ type: "text", text: "answer" }] });
			}
			w.finished.resolve();
			expect((await done).result.stopReason).toBe("end_turn");
			if (participant) expect(participant.traffic).toHaveLength(0);
			const calls = frames.filter(
				(f) => f.params?.method === "tools/call",
			).length;
			expect(calls).toBe(enabled ? 1 : 0);
			if (!enabled)
				expect(frames.some((f) => f.method?.startsWith("mcp/"))).toBe(false);
			const inspect = JSON.stringify([frames, printed, w.opened]);
			for (const marker of [SECRET_ENV, SECRET_HEADER])
				expect(inspect).not.toContain(marker);
			noteResult({
				peer: process.env.MODE,
				flag: flag ?? "unset",
				clientKey,
				acp: enabled,
				setup: replies.map((r) => Object.keys(r.result._meta || {})),
				setupAccepted: true,
				automaticResume: true,
				installed: count,
				shared,
				participantCallbacks: participant?.traffic.length,
				calls,
				endTurn: true,
				notice: /skipp|unsupported|ignored|not forwarded/i.test(
					JSON.stringify(frames.slice(setupStart)),
				),
				canaryReturned: false,
			});
			if (process.env.MODE === "router" && flag === "1") {
				const stopped = new Promise((resolve) => child.once("exit", resolve));
				child.stdin.end();
				await stopped;
				frames.length = 0;
				child = launch("0");
				createInterface({ input: child.stdout }).on("line", receive);
				const back = await rpc("initialize", {
					protocolVersion: 2,
					info,
					clientInfo: info,
					capabilities: {},
					clientCapabilities: {},
				});
				expect(back.result.agentCapabilities.mcpCapabilities.acp).toBe(false);
				expect(
					(
						await rpc("session/load", {
							sessionId,
							cwd: "/fixture",
							mcpServers: [{ ...stdio, name: "t3-code" }],
						})
					).result,
				).toBeDefined();
				w.started = deferred<void>();
				w.finished = deferred<void>();
				const again = rpc("session/prompt", {
					sessionId,
					prompt: [{ type: "text", text: "second prompt" }],
				});
				await w.started.promise;
				const { connectionId } = (await workerRequest(w, "mcp/connect", {
					serverId: w.opened[0]!.mcpServers[0].serverId,
				})) as { connectionId: string };
				const offline = await errorOf(
					workerRequest(w, "mcp/message", {
						connectionId,
						method: "tools/call",
						params: { name: "echo", arguments: {} },
					}),
				);
				expect(offline.code).toBe(-32000);
				w.finished.resolve();
				expect((await again).result.stopReason).toBe("end_turn");
				expect(frames.filter((f) => f.method?.startsWith("mcp/"))).toHaveLength(
					0,
				);
				noteResult({
					peer: "router",
					change: "1 to 0",
					sameConversation: true,
					acp: false,
					offline: offline.code,
					callbacks: 0,
					endTurn: true,
				});
			}
			expect((await rpc("session/close", { sessionId })).result).toBeDefined();
		} finally {
			child?.kill();
			await transport.close();
			listener.stop(true);
		}
	}, 15000);
}

if (process.env.MODE === "router") {
	for (const forward of [false, true]) {
		test("direct WebSocket client / opted in " + forward, async () => {
			const transport = createRemoteTransport({
				enabled: async () => true,
				authenticate: async ({ token }) =>
					token === "fixture" ? identity : null,
				agentFor: (person) => middleman.agentFor(person),
			});
			const receiveFrame = transport.websocket.message;
			const incoming = [];
			transport.websocket.message = (socket, data) => {
				incoming.push(JSON.parse(String(data)));
				return receiveFrame(socket, data);
			};
			const listener = serveRemoteTransport({ transport, port: 0 });
			const sock = new WebSocket("ws://127.0.0.1:" + listener.port + "/acp", {
				headers: { Authorization: "Bearer fixture" },
			});
			const received = [];
			sock.onmessage = (e) => received.push(JSON.parse(String(e.data)));
			const rpc = async (id: number, method: string, params: object) => {
				sock.send(JSON.stringify({ jsonrpc: "2.0", method, params, id }));
				await waitFor(() =>
					expect(received.some((m) => m.id === id)).toBe(true),
				);
				return received.find((m) => m.id === id);
			};
			try {
				await waitFor(() => expect(sock.readyState).toBe(1));
				const init = await rpc(1, "initialize", {
					protocolVersion: 1,
					clientCapabilities: {},
					_meta: { [key]: forward },
				});
				expect(init.result.agentCapabilities.mcpCapabilities.acp).toBe(forward);
				const servers = [
					{
						name: "local",
						command: "/inert",
						args: [],
						env: [{ name: "TEST", value: SECRET_ENV }],
					},
					{
						name: "http",
						type: "http",
						url: "https://example.invalid",
						headers: [{ name: "TEST", value: SECRET_HEADER }],
					},
				];
				const reply = await rpc(2, "session/new", {
					cwd: "/fixture",
					mcpServers: servers,
				});
				expect(incoming.find((m) => m.id === 2).params.mcpServers).toEqual(
					servers,
				);
				if (forward) expect(reply.error.code).toBe(-32602);
				else {
					expect(reply.result.sessionId).toBeDefined();
					expect(
						workers.get(reply.result.sessionId).opened[0].mcpServers,
					).toEqual([]);
					await rpc(3, "session/close", { sessionId: reply.result.sessionId });
				}
				for (const marker of [SECRET_HEADER, SECRET_ENV])
					expect(JSON.stringify([printed, received])).not.toContain(marker);
				noteResult({
					direct: true,
					forward,
					fullEntriesAtBroker: true,
					outcome: reply.error?.code ?? "ok",
					markersInRepliesOrCapturedLogs: false,
				});
			} finally {
				sock.close();
				await transport.close();
				listener.stop(true);
			}
		});
	}
}
