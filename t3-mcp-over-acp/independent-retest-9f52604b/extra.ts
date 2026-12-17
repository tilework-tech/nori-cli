for (const exitAfterBoth of [false, true])
	test(
		"both servers must remain connected through setup, exit=" + exitAfterBoth,
		async () => {
			const { a, sessionId, w } = await start();
			workerTraits.exitAfterBoth = exitAfterBoth;
			const setup = await outcome(attach(a, sessionId, pair));
			workerTraits.exitAfterBoth = false;
			const changes = messages("fromWorker")
				.filter((m) => m.method?.startsWith("mcp/"))
				.map((m) => m.method);
			const discovery = [];
			for (const link of w.links.values())
				discovery.push(
					await outcome(init(w, link).then(() => listTools(w, link))),
				);
			show({
				probe: "both connected before setup reply",
				exitAfterBoth,
				changes,
				setup,
				discovery,
			});
			expect(changes).toEqual([
				"mcp/connect",
				"mcp/connect",
				...(exitAfterBoth ? ["mcp/disconnect"] : []),
			]);
			expect(setup).toBe(exitAfterBoth ? -32603 : "ok");
			expect(discovery).toEqual(exitAfterBoth ? [-32002] : ["ok", "ok"]);
		},
	);

for (const queued of ["tools/list", "tools/call"])
	for (const action of [
		"same-ID",
		"same-ID then close A",
		"close A then same-ID",
		"different-ID",
	])
		test(
			"queued " + queued + " on change of declaring attachment: " + action,
			async () => {
				const gate = deferred();
				const a = await connectClient({ hold: gate.promise, delayAt: 2 });
				const sessionId = await newSession(a);
				const w = workers.get(sessionId);
				const link = [...w.links.values()][0];
				await init(w, link);
				const b = await connectClient({ clientId: "keeper" });
				await attach(b, sessionId, []);
				const current = { ...ACP_SERVER, serverId: "second" };
				await attach(a, sessionId, [current]);
				const one = outcome(listTools(w, link));
				await waitFor(() =>
					expect(a.traffic.some((t) => t.params.serverId === "second")).toBe(
						true,
					),
				);
				const two = outcome(
					queued === "tools/list"
						? listTools(w, link)
						: workerRequest(w, "mcp/message", {
								connectionId: link,
								method: "tools/call",
								params: { name: "synthetic_echo", arguments: {} },
							}),
				);
				const work = (side) =>
					messages(side).filter(
						(m) =>
							m.method === "mcp/message" &&
							["tools/list", "tools/call"].includes(m.params.method) &&
							m.id != null,
					);
				await waitFor(() => expect(work("fromWorker")).toHaveLength(2));
				await Bun.sleep(100);
				const ids = work("fromWorker").map((m) => m.id);
				expect(work("fromWorker").map((m) => m.params.method)).toEqual([
					"tools/list",
					queued,
				]);
				expect(new Set(ids).size).toBe(2);
				const replies = () => ids.map((id) => responses("toWorker", id));
				const counts = () =>
					["toPeer", "toPeer-keeper"].map((side) => work(side).length);
				expect(counts()).toEqual([0, 0]);
				expect(replies()).toEqual([[], []]);
				const closeA = () =>
					a.connection.agent.request("session/close", {
						sessionId,
						_meta: { "nori/releaseWhenUnattached": true },
					});
				if (action === "close A then same-ID") await closeA();
				await attach(b, sessionId, [
					action === "different-ID"
						? { ...current, serverId: "third" }
						: current,
				]);
				if (action === "same-ID then close A") await closeA();
				await Bun.sleep(250);
				const early = replies();
				gate.resolve({ connectionId: "retired" });
				const outcomes = await Promise.all([one, two]);
				await Bun.sleep(120);
				const afterLate = replies(),
					beforeFresh = counts();
				const trace = (peer) =>
					peer.traffic.map((t) => [
						t.params.method ?? t.method,
						t.params.serverId ?? t.params.connectionId,
					]);
				const oldTraffic = trace(a),
					replacementTraffic = trace(b);
				const fresh = await outcome(listTools(w, link));
				await Bun.sleep(100);
				const final = replies(),
					afterFresh = counts();
				show({
					probe: "attachment",
					queued,
					action,
					ids,
					early,
					afterLate,
					outcomes,
					oldTraffic,
					replacementTraffic,
					beforeFresh,
					fresh,
					afterFresh,
					final,
				});
				expect(fresh).toBe("ok");
				expect(afterFresh).toEqual([0, beforeFresh[1] + 1]);
				expect(oldTraffic).toContainEqual(["mcp/disconnect", "retired"]);
				expect({ early, afterLate, final, beforeFresh }).toEqual({
					early: [[-32000], [-32000]],
					afterLate: [[-32000], [-32000]],
					final: [[-32000], [-32000]],
					beforeFresh: [0, 0],
				});
			},
		);
