#!/usr/bin/env bash
set -euo pipefail
here=$(dirname "$(realpath "$0")")
broker=$(realpath "$1")
fixture=$(realpath "$2")
tmp=$(mktemp -d "$PWD/probe.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
mkdir -p home test/features/acp-middleman
ln -s "$broker"/{node_modules,src,tsconfig.json} .
ln -s "$fixture/test/fixtures" test/fixtures
file=test/features/acp-middleman/check.test.ts
# Use identical synthetic peers on both products. Observe the SDK stream at
# each external boundary. Allow a scripted shim to exit during setup.
python3 - "$fixture/test/features/acp-middleman/mcp-over-acp.test.ts" >"$file" <<'PY'
import sys
s=open(sys.argv[1]).read().split("describe('MCP-over-ACP capability'")[0]
for old,new in [
 ("const toAgent = new TransformStream()", "const toAgent = tap('toWorker')"),
 ("const toClient = new TransformStream()", "const toClient = tap('fromWorker')"),
 ("middleman.agentFor({","observedAgent({"),
 ("worker.links.set(server.serverId!, connectionId);","""worker.links.set(server.serverId!, connectionId);
        if (workerTraits.exitFirst && server === given[0]) {
          await workerRequest(worker, 'mcp/disconnect', {connectionId});
          worker.links.delete(server.serverId!);
        }"""),
 ("args.hold != null && connections === 1","args.hold != null && connections === (args.delayAt ?? 1)")
]:
 assert s.count(old)==1,old
 s=s.replace(old,new)
print(s)
PY
cat "$here/probe.ts" >> "$file"
env -i PATH="$PATH" HOME="$tmp/home" NORI_ORG=local bun test --max-concurrency 1 --timeout 8000 "./$file"
