// Isolated real adapter and worker tunnel with an inert local model endpoint.
// Compare installation before session/new against late session/resume.
import {
	mkdirSync,
	mkdtempSync,
	writeFileSync,
	symlinkSync,
	copyFileSync,
	rmSync,
} from "node:fs";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { spawn } from "node:child_process";
import assert from "node:assert/strict";
const [broker, runtime, nori] = (
	import.meta.main
		? process.argv.slice(2)
		: [process.env.BROKER, process.env.RUNTIME, process.env.NORI_BIN]
).map((x) => resolve(x));
const { createMcpTunnel } = await import(
	join(broker, "bootstrap/scripts/sprite-acp-bridge/mcp-over-acp.ts")
);
const agent = process.env.ADAPTER === "claude" ? "claude" : "codex";
const packageName = agent === "codex" ? "codex-acp" : "claude-agent-acp";
export async function launch(managed, late, exercise = null) {
	let model = [],
		reviews = 0;
	const provider = Bun.serve({
		hostname: "127.0.0.1",
		port: 0,
		async fetch(req) {
			if (/\/(responses|messages)$/.test(new URL(req.url).pathname)) {
				const body = await req.text();
				const parsed = JSON.parse(body);
				const tools = parsed.tools ?? [];
				const review = parsed.text?.format?.schema?.properties?.outcome != null;
				let reviewText = "";
				if (review) {
					// The local model also handles Codex's separate structured review request.
					const action = parsed.input
						.at(-1)
						.content.map((x) => x.text)
						.find(
							(x) => x?.trim().startsWith("{") && x.includes("mcp_tool_call"),
						);
					assert.deepEqual(JSON.parse(action), {
						arguments: {},
						server: "t3-code",
						tool: "mcp_tool_call",
						tool_name: "echo",
					});
					reviews++;
					reviewText = JSON.stringify({
						outcome: "allow",
						risk_level: "low",
						user_authorization: "high",
						rationale: "Requested local inert echo with empty arguments.",
					});
				}
				const main =
					!review &&
					body.includes("Call the echo tool once.") &&
					tools.length > 0;
				const echo = tools.find(
					(t) =>
						/^mcp__t3[-_]code__echo$/.test(t.name) ||
						(/^mcp__t3[-_]code$/.test(t.name) &&
							t.tools?.some((t) => t.name === "echo")),
				);
				const deferred =
					body.includes("mcp__t3-code__echo") &&
					tools.some((t) => t.name === "ToolSearch");
				if (main)
					model.push({
						echo: !!echo,
						deferred,
						returned:
							agent === "codex"
								? parsed.input.some(
										(x) =>
											x.type === "function_call_output" &&
											x.call_id === "call_fixture" &&
											JSON.stringify(x.output).includes("fixture-answer"),
									)
								: parsed.messages.some(
										(m) =>
											Array.isArray(m.content) &&
											m.content.some(
												(c) =>
													c.type === "tool_result" &&
													JSON.stringify(c.content).includes("fixture-answer"),
											),
									),
					});
				const search = main && !echo && deferred && model.length === 1;
				const call =
					main &&
					agent === "claude" &&
					(search ||
						(!!echo && model.length <= 2 && !body.includes("fixture-answer")));
				const stream = (events) =>
					new Response(
						events
							.map(
								(e) =>
									"event: " + e.type + "\ndata: " + JSON.stringify(e) + "\n\n",
							)
							.join(""),
						{ headers: { "Content-Type": "text/event-stream" } },
					);
				if (agent === "claude") {
					const message = {
						id: "msg_fixture",
						type: "message",
						role: "assistant",
						model: parsed.model,
						content: [],
						stop_reason: null,
						stop_sequence: null,
						usage: { input_tokens: 10, output_tokens: 0 },
					};
					const content_block = call
						? {
								type: "tool_use",
								id: "toolu_fixture" + model.length,
								name: search ? "ToolSearch" : echo.name,
								input: {},
							}
						: { type: "text", text: "" };
					const delta = call
						? {
								type: "input_json_delta",
								partial_json: search
									? JSON.stringify({ query: "select:mcp__t3-code__echo" })
									: "{}",
							}
						: { type: "text_delta", text: "OK" };
					const stop_reason = call ? "tool_use" : "end_turn";
					if (!parsed.stream)
						return Response.json({
							...message,
							content: [{ type: "text", text: "OK" }],
							stop_reason: "end_turn",
						});
					return stream([
						{ type: "message_start", message },
						{ type: "content_block_start", index: 0, content_block },
						{ type: "content_block_delta", index: 0, delta },
						{ type: "content_block_stop", index: 0 },
						{
							type: "message_delta",
							delta: { stop_reason, stop_sequence: null },
							usage: { output_tokens: 4 },
						},
						{ type: "message_stop" },
					]);
				}
				const item =
					main && echo && model.length === 1
						? {
								id: "fc_fixture",
								type: "function_call",
								status: "completed",
								call_id: "call_fixture",
								name: echo.type === "namespace" ? "echo" : echo.name,
								...(echo.type === "namespace" ? { namespace: echo.name } : {}),
								arguments: "{}",
							}
						: {
								id: "msg_fixture",
								type: "message",
								role: "assistant",
								status: "completed",
								content: [
									{
										type: "output_text",
										text: review ? reviewText : "OK",
										annotations: [],
									},
								],
							};
				return stream([
					{
						type: "response.created",
						response: { id: "resp_fixture", status: "in_progress" },
					},
					{ type: "response.output_item.done", output_index: 0, item },
					{
						type: "response.completed",
						response: {
							id: "resp_fixture",
							status: "completed",
							output: [item],
						},
					},
				]);
			}
			return Response.json(
				{ error: { message: "synthetic end of test" } },
				{ status: 400 },
			);
		},
	});
	const home = mkdtempSync(join(process.cwd(), "a-")),
		cwd = join(home, "org/workspace"),
		bin = join(home, ".local/bin");
	for (const d of [cwd, bin, home + "/.codex", home + "/.nori/npm"])
		mkdirSync(d, { recursive: true });
	symlinkSync(runtime, home + "/.nori/npm/cli-runtime");
	symlinkSync(nori, bin + "/nori");
	copyFileSync(
		join(broker, "bootstrap/scripts/agent-runtime/nori-managed-host.sh"),
		bin + "/nori-managed-host.sh",
	);
	writeFileSync(
		bin + "/" + packageName,
		'#!/bin/sh\nexec bun "$HOME/.nori/npm/cli-runtime/node_modules/@agentclientprotocol/' +
			packageName +
			'/dist/index.js"\n',
		{ mode: 0o755 },
	);
	const base = "http://127.0.0.1:" + provider.port;
	writeFileSync(
		home + "/.codex/config.toml",
		[
			'model_provider="fixture"',
			'model="gpt-5.4"',
			"check_for_update_on_startup=false",
			"[model_providers.fixture]",
			'name="fixture"',
			'wire_api="responses"',
			'base_url="' + base + '/v1"',
			"requires_openai_auth=false",
			"[analytics]",
			"enabled=false",
			'[projects."' + cwd + '"]',
			'trust_level="trusted"',
		].join("\n"),
	);
	// Match the pinned worker's Claude defaults strictly inside the inert test home.
	if (agent === "claude") {
		mkdirSync(home + "/.claude");
		writeFileSync(
			home + "/.claude/settings.json",
			JSON.stringify({
				env: { ENABLE_CLAUDEAI_MCP_SERVERS: "false" },
				model: "claude-opus-5-5",
				permissions: {
					defaultMode: "bypassPermissions",
					deny: ["Bash", "Write", "Edit"],
				},
				disableClaudeAiConnectors: true,
				disableRemoteControl: true,
				disableWorkflows: true,
				skipDangerousModePermissionPrompt: true,
			}),
		);
	}
	const seen: string[] = [],
		calls: object[] = [];
	let publishedResult = false,
		classifierUnavailable = false;
	let input: ReadableStreamDefaultController<unknown>;
	const readable = new ReadableStream({
		start(c) {
			input = c;
		},
	});
	const tunnel = createMcpTunnel({
		socketPath: home + "/shim.sock",
		log: console.warn,
		send: ({ message }) => {
			if (exercise) return input.enqueue(JSON.parse(message));
			const { id, method, params } = JSON.parse(message);
			seen.push(params.method ?? method);
			if (params.method === "tools/call")
				calls.push({
					name: params.params.name,
					arguments: params.params.arguments,
				});
			if (id == null) return;
			const result =
				method === "mcp/connect"
					? { connectionId: "fixture-link" }
					: params.method === "initialize"
						? {
								protocolVersion: "2025-06-18",
								capabilities: { tools: {} },
								serverInfo: { name: "test", version: "1" },
							}
						: params.method === "tools/call"
							? { content: [{ type: "text", text: "fixture-answer" }] }
							: params.method === "tools/list"
								? {
										tools: [
											{
												name: "echo",
												description: "Synthetic echo",
												inputSchema: { type: "object" },
											},
										],
									}
								: {};
			tunnel.takeFromBroker({
				text: JSON.stringify({ jsonrpc: "2.0", id, result }),
			});
		},
	});
	tunnel.listen();
	await Bun.sleep(40);
	assert(tunnel.listening());
	const child = spawn(
		managed ? "bash" : bin + "/" + packageName,
		managed ? [bin + "/nori-managed-host.sh", agent] : [],
		{
			cwd,
			detached: true,
			env: {
				PATH: bin + ":" + runtime + "/node_modules/.bin:" + process.env.PATH,
				HOME: home,
				CODEX_HOME: home + "/.codex",
				CODEX_PATH: runtime + "/node_modules/.bin/codex",
				OPENAI_BASE_URL: base + "/v1",
				HTTP_PROXY: base,
				HTTPS_PROXY: base,
				NO_PROXY: "127.0.0.1,localhost",
				...(agent === "claude"
					? {
							CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1",
							DISABLE_AUTOUPDATER: "1",
							CLAUDE_CODE_EXECUTABLE: runtime + "/node_modules/.bin/claude",
							ANTHROPIC_API_KEY: "fixture",
							ANTHROPIC_BASE_URL: base,
						}
					: {}),
				OTEL_SDK_DISABLED: "true",
				RAYON_NUM_THREADS: "1",
				TOKIO_WORKER_THREADS: "2",
			},
		},
	);
	const lines = exercise
		? null
		: createInterface({ input: child.stdout })[Symbol.asyncIterator]();
	child.stderr.on("data", (b) => {
		if (process.env.DEBUG) process.stderr.write(b);
	});
	let n = 0;
	async function rpc(method, params) {
		const id = ++n;
		child.stdin.write(
			tunnel.rewriteForHarness({
				text: JSON.stringify({ jsonrpc: "2.0", id, method, params }),
			}) + "\n",
		);
		while (true) {
			const row = await Promise.race([
				lines.next(),
				Bun.sleep(20000).then(() => {
					throw Error("timeout " + method);
				}),
			]);
			if (row.done) throw Error("EOF " + method);
			const msg = JSON.parse(row.value);
			if (msg.method === "session/request_permission") {
				const once = msg.params.options.find((o) => o.kind === "allow_once");
				assert(once && JSON.stringify(msg.params.toolCall).includes("echo"));
				child.stdin.write(
					JSON.stringify({
						jsonrpc: "2.0",
						id: msg.id,
						result: {
							outcome: { outcome: "selected", optionId: once.optionId },
						},
					}) + "\n",
				);
			}
			if (msg.params?.update?.sessionUpdate === "tool_call_update") {
				publishedResult ||= row.value.includes("fixture-answer");
				classifierUnavailable ||= row.value.includes("Classifier unavailable");
			}
			if (msg.id !== id || msg.method) continue;
			if (msg.error) throw Error(method + " " + JSON.stringify(msg.error));
			return msg.result;
		}
	}
	try {
		if (exercise) {
			const methods = [];
			child.stderr.resume();
			createInterface({ input: child.stdout }).on("line", (line) =>
				input.enqueue(JSON.parse(line)),
			);
			const workerStream = {
				readable,
				writable: new WritableStream({
					write(frame) {
						if (frame.method?.startsWith("session/"))
							methods.push([
								frame.method,
								frame.params.mcpServers?.map((s) => s.name),
							]);
						const text = JSON.stringify(frame);
						if (!tunnel.takeFromBroker({ text }))
							child.stdin.write(tunnel.rewriteForHarness({ text }) + "\n");
					},
				}),
			};
			return await exercise({ methods, model, workerStream, cwd });
		}
		const init = await rpc("initialize", {
			protocolVersion: 1,
			clientCapabilities: {},
			clientInfo: { name: "nori-broker", version: "0.1.0" },
		});
		const mcpServers = [
			{ type: "acp", name: "t3-code", serverId: "fixture-route" },
		];
		const { sessionId } = await rpc("session/new", {
			cwd,
			mcpServers: late ? [] : mcpServers,
		});
		const reopen = init.agentCapabilities.sessionCapabilities?.resume
			? "session/resume"
			: init.agentCapabilities.loadSession
				? "session/load"
				: null;
		if (late && reopen) await rpc(reopen, { sessionId, cwd, mcpServers });
		await Bun.sleep(20);
		model = [];
		reviews = 0;
		const outcome = await rpc("session/prompt", {
			sessionId,
			prompt: [{ type: "text", text: "Call the echo tool once." }],
		});
		await Bun.sleep(300);
		assert(model.length, "no local model request");
		console.log(
			JSON.stringify({
				agent,
				managed,
				late,
				reopen,
				setup: "success",
				stop: outcome.stopReason,
				model,
				seen,
				reviews,
				calls,
				publishedResult,
				classifierUnavailable,
				discovery: seen.includes("tools/list"),
			}),
		);
		assert.equal(outcome.stopReason, "end_turn");
		if (agent === "claude" || !late || process.env.STRICT) {
			assert(seen.includes("tools/list"));
			assert(model.some((m) => m.echo));
			assert.equal(calls[0]?.name, "echo");
			assert.equal(seen.filter((m) => m === "tools/call").length, 1);
			assert(model.some((m) => m.returned));
		}
	} catch (e) {
		if (exercise) throw e;
		console.error({ managed, late, seen, error: String(e) });
		process.exitCode = 1;
	} finally {
		child.stdin.end();
		try {
			process.kill(-child.pid!, "SIGTERM");
		} catch {}
		tunnel.reset();
		provider.stop(true);
		await Bun.sleep(250);
		rmSync(home, { force: true, recursive: true });
	}
}
if (import.meta.main) {
	for (const managed of [false, true])
		await launch(managed, !!process.env.LATE);
	process.exit(process.exitCode ?? 0);
}
