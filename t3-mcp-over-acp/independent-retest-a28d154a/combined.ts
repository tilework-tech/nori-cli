const { launch } = await import(process.env.PROBE);
let workerStream: Stream, workdir: string, actualClient: AcpClient | undefined;
const selected = process.env.ADAPTER;
const late = !!process.env.LATE;
const servers = [{ type: "acp", name: "t3-code", serverId: "t3-code" }];
const answer = ({ params }) => {
	switch (params.method) {
		case "initialize":
			return {
				protocolVersion: "2025-06-18",
				capabilities: { tools: {} },
				serverInfo: { name: "fixture", version: "1" },
			};
		case "tools/list":
			return {
				tools: [
					{
						name: "echo",
						description: "Synthetic echo",
						inputSchema: { type: "object" },
					},
				],
			};
		case "tools/call":
			expect(params.params.name).toBe("echo");
			return { content: [{ type: "text", text: "fixture-answer" }] };
		default:
			return {};
	}
};
for (const managed of [false, true])
	test(
		"broker plus " + selected + " managed=" + managed + " late=" + late,
		async () => {
			try {
				await launch(
					managed,
					late,
					async ({ methods, model, workerStream: stream, cwd }) => {
						workerStream = stream;
						workdir = cwd;
						delete process.env.NORI_MCP_OVER_ACP_CONFIRM_MS;
						const owner = await connectClient({ answer });
						const sessionId = await newSession({
							...owner,
							mcpServers: late ? [] : servers,
						});
						const peer = late
							? await connectClient({ answer, clientId: "retry" })
							: owner;
						const attempts = [];
						if (late)
							for (let i = 0; i < 2; i++) {
								const result = await peer.connection.agent
									.request("session/resume", {
										sessionId,
										cwd: "/fixture",
										mcpServers: servers,
									})
									.then(
										() => "accepted",
										(e) => ({ code: e.code, message: e.message }),
									);
								attempts.push(result);
								if (result === "accepted") break;
							}
						if (late && !attempts.includes("accepted")) {
							process.stdout.write(
								JSON.stringify({ selected, managed, late, methods, attempts }) +
									"\n",
							);
							for (const r of attempts) expect(r.code).toBe(-32603);
							return;
						}
						const result = await peer.connection.agent.request(
							"session/prompt",
							{
								sessionId,
								prompt: [{ type: "text", text: "Call the echo tool once." }],
							},
						);
						const callbacks = peer.traffic.map(
							(t) => t.params.method ?? t.method,
						);
						const ids = peer.traffic
							.filter((t) => t.method === "mcp/connect")
							.map((t) => t.params.serverId);
						process.stdout.write(
							JSON.stringify({
								selected,
								managed,
								late,
								methods,
								attempts,
								callbacks,
								ids,
								model,
								stop: result.stopReason,
							}) + "\n",
						);
						expect(result.stopReason).toBe("end_turn");
						expect(callbacks.filter((m) => m === "tools/call")).toHaveLength(1);
						expect(callbacks).toContain("tools/list");
						expect(ids).toEqual(["t3-code"]);
						expect(model.some((m) => m.echo)).toBe(true);
						expect(model.some((m) => m.returned)).toBe(true);
					},
				);
			} finally {
				actualClient?.close();
			}
		},
	);
