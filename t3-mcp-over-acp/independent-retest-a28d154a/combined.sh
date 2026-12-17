#!/usr/bin/env bash
set -euo pipefail
broker=$(realpath "$1")
proof=$(dirname "$(realpath "$0")")
scratch=$(mktemp -d "$PWD/mcp-test.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"
mkdir -p home test/features/acp-middleman
ln -s "$broker"/{node_modules,src,tsconfig.json} .
ln -s "$broker/test/fixtures" test/fixtures
file=test/features/acp-middleman/independent.test.ts
sed "/^describe('MCP-over-ACP capability'/,\$d" "$broker/test/features/acp-middleman/mcp-over-acp.test.ts" >"$file"
# Use the SDK fixture's real broker. Replace only its scripted machine with
# the same isolated CLI launch and local model as the adapter-only controls.
python3 - "$file" <<'PY'
import sys
s=open(sys.argv[1]).read()

i=s.index("    const toAgent =")
j=s.index("    return {\n      identity:",i)
s=s[:i]+"""
    const acp = new AcpClient({
      stream: workerStream, label: 'local-cli', agent: selected,
      cwd: workdir, transcriptId: args.sessionId,
      workerSupportsMcpOverAcp: true, requestIdPrefix: crypto.randomUUID()
    })
    actualClient=acp
    await acp.initialize()
    const opened=await acp.sessionNew()
"""+s[j:]
s=s.replace('agentSessionId: `native-${args.sessionId}`','agentSessionId: opened.session_id').replace('client: worker.acp','client: acp').replace("harness: 'claude'","harness: selected")
open(sys.argv[1],'w').write(s)
PY
cat "$proof/combined.ts" >>"$file"
env -i HOME="$scratch/home" PATH="$PATH" NORI_ORG=local PROBE="$proof/adapter.ts" BROKER="$broker" RUNTIME="$(realpath "$2")" NORI_BIN="$(realpath "$3")" ADAPTER="${ADAPTER:-codex}" LATE="${LATE:-}" bun test --timeout 45000 --max-concurrency 1 "./$file"
