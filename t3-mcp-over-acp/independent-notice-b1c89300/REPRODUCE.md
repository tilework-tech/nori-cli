# Repeat with synthetic data

Use the Sessions head in [ci-3722.json](ci-3722.json), the registry head in [ci-324.json](ci-324.json), [Handroll #39](https://github.com/tilework-tech/nori-handroll/tree/f7a02bc2bbb70a7778065de382b7d1aff964309c) and [stock T3 Code v0.1.16](https://github.com/pingdotgg/t3code/tree/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff). Handroll here is a local build from that PR, not the installed stable release. No edits to any of these four sources.

Bun 1.4.2, locked ACP SDK 1.5.0, Rust 1.93.0, Zig 0.14.1 as C compiler/linker. The npm launcher `t3@0.1.16` fetched its Linux x64 distribution. SHA-256 of the local binaries follows.

```text
2b1bf68473172390ea36885fb73cb5ef1c93e1d5f8d6afcfc380ae607a1f3957  t3
af576297446415880141a1933f57df88f5992d26bb2dc05eb51d81483a3aa355  nori-handroll
```

Set absolute paths for BROKER (Sessions broker/server), HANDROLL (Rust checkout), PROOF (this folder), HR (built nori-handroll executable) and T3 (the release executable). Use a new scratch directory with no dotenv files or hosted credentials. Set the target directory as desired. Build once with `cargo build --locked -j 2 --manifest-path "$HANDROLL/Cargo.toml" -p nori-handroll` and restore existing broker dependencies with `bun install --frozen-lockfile --ignore-scripts` in BROKER.

```bash
mkdir -p home tmp test/features/acp-middleman demo data/userdata
git init -q demo
root=$PWD
ln -s "$BROKER"/{node_modules,src,tsconfig.json} .
ln -s "$BROKER/test/fixtures" test/fixtures
file=test/features/acp-middleman/mcp-over-acp.test.ts
clean=(env -i "PATH=$PATH" "HOME=$root/home" "TMPDIR=$root/tmp" NORI_ORG=local)
(cd "$BROKER" && "${clean[@]}" bun test --max-concurrency 1 \
  ./test/features/acp-middleman/mcp-over-acp-hub.test.ts "./$file" \
  ./test/fleet/acp-bridge-mcp-over-acp.test.ts)
bash "$PROOF/../independent-retest-f7a02bc2/run.sh" "$BROKER" "$HR" router
```

The last command uses the [previously published transport controls](https://github.com/tilework-tech/nori-cli/tree/afec1cca86b1bd18b6e5594e92f3c706cbdc69f7/t3-mcp-over-acp/independent-retest-f7a02bc2) with the full CLI as the peer. The name “router” selects assertion mode. Run the following additional SDK check separately. Expect nonzero on the reviewed head for close and overlap.

```bash
extra=test/features/acp-middleman/lifecycle.test.ts
sed -n '1,530p;2243,2294p' "$BROKER/$file" >"$extra"
cat "$PROOF/lifecycle.ts.txt" >>"$extra"
"${clean[@]}" bun test --max-concurrency 1 --timeout 5000 "./$extra"
```

For the actual T3 path, keep the broker alive across steps. The fixture appends a driver to the stock setup, observes incoming messages and uses the scripted worker’s normal ACP client requests. It does not fabricate notices or T3 tool results. The timeout allows 30 minutes. Store pairing details only in private scratch space.

```bash
umask 077
localtest=test/features/acp-middleman/local.test.ts
sed -n '1,530p' "$BROKER/$file" >"$localtest"
cat "$PROOF/fixture.ts.txt" >>"$localtest"
nohup "${clean[@]}" bun test --max-concurrency 1 "./$localtest" >trace 2>&1 </dev/null &
echo '{"auth":{"idToken":"fixture","idTokenExpiresAt":4102444800000}}' >home/.nori-config.json
cat >data/userdata/settings.json <<JSON
{
  "providerInstances":{
    "acpRegistry_test":{"driver":"acpRegistry","displayName":"Local review","enabled":true,
      "config":{"source":"local","commandPath":"$HR","commandArgs":["acp","--type","cloud","--org","http://127.0.0.1:41723"],"customModels":["fixture"]}},
    "codex":{"driver":"codex","enabled":false},
    "claudeAgent":{"driver":"claudeAgent","enabled":false}
  },
  "mcpServers":{"notes":{"enabled":true,"transport":{"type":"stdio","command":"/bin/true","args":[],"env":[]}}}
}
JSON
t3env=(env -i "PATH=$PATH" "HOME=$root/home" "T3CODE_HOME=$root/data" DO_NOT_TRACK=1 NORI_CLOUD_TRANSPORT=acp)
start_t3() {
  nohup "${t3env[@]}" "$@" "$T3" serve --no-browser --host 127.0.0.1 --port 41724 "$root/demo" >t3.log 2>&1 </dev/null &
  server=$!
}
t3_local() { "${t3env[@]}" "$T3" "$@"; }
start_t3 NORI_CLOUD_FORWARD_MCP=1
```

After the server starts, pair its web UI locally on port 41724. Never share its pairing token. The local provider command should resolve directly to HR. T3’s capability discovery can open extra sessions with empty lists. Match the prompted transcript IDs in the [observations](broker.jsonl).

1. Run `t3_local project add "$root/demo"` and `t3_local thread start "$root/demo" 'Check shared tools' --provider acpRegistry_test --model fixture --title 'Shared tools' --wait --json >trial1`. Save `id=$(jq -r .threadId trial1)`. Open Shared tools in T3 and expand the info row. Compare `t3_local thread show "$id" --json`.
2. After each completed turn, `touch replay` and let the fixture consume the marker. This attaches a fresh, non-forwarding SDK reader and checks both the local store and replay, including a positive check for the reply. Use `touch drop` after the first replay. Wait for automatic resume in trace. Run `t3_local thread send "$id" 'Check after reconnect' --wait --json`. Reload the UI and inspect the first two turns. Run `python3 "$PROOF/projection.py.txt" trial1` for a read-only projection.
3. Terminate just T3 with `kill -TERM "$server"` and wait for it to exit. Observe session/close. Restart with `start_t3 NORI_CLOUD_FORWARD_MCP=1`, reload the UI and check the same projection before sending anything. Run `t3_local thread send "$id" 'Check after T3 restart' --wait --json`. Inspect the projection again.
4. Restart T3 with forwarding enabled and an additional entry `"search":{"enabled":true,"transport":{"type":"http","url":"http://127.0.0.1:41999/inert","headers":[]}}` in mcpServers. Use an unused loopback port. Start a fresh thread and expand both rows. Restore the original notes-only settings and restart using `start_t3` with no opt-in. Start another thread. Check the broker trace and corresponding projection each time.
5. Stop T3 and `touch stop` for the fixture. Keep only synthetic observations. The trace records truncated tool answers, not a full wire dump. The screenshots were captured by Playwright in the stock web UI.
