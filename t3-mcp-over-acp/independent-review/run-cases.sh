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
extra=()
if [[ "${2:-}" == no-reopen || "${2:-}" == old || "${2:-}" == native ]]; then
 if [[ "$2" == native ]]; then
   extra+=(NORI_NATIVE_SELF_HOST=1 NORI_IDENTITY_MODE=local NORI_CONTROL_PLANE=local NORI_SELF_HOST_RUNTIME=managed-host)
 fi
 if [[ "$2" == no-reopen ]]; then
  sed -i -e "s/loadSession: true/loadSession: false/" -e "s/sessionCapabilities: { resume: {} }/sessionCapabilities: {}/" "$file"
 else
   sed -i 's/worker.acp.workerSupportsMcpOverAcp = true/worker.acp.workerSupportsMcpOverAcp = false/' "$file"
 fi
 cat >> "$file" <<'CASE'
test("unsupported setup",async()=>{
 const a=await connectClient(),sessionId=await newSession(a)
 const run=await runningTurn({...a,sessionId})
 run.worker.finished.resolve()
 const result=await run.turn
 process.stdout.write(JSON.stringify({case:process.env.MODE,advertised:a.initialized.agentCapabilities.mcpCapabilities.acp,installed:run.installed??[],stop:result.stopReason})+"\n")
})
CASE
else
cat "$proof/review-cases.ts" >>"$file"
fi
env -i HOME="$scratch/home" PATH="$PATH" NORI_ORG=local MODE="${2:-normal}" PEER="${PEER:-}" STRICT="${STRICT:-}" "${extra[@]}" bun test --max-concurrency 1 "./$file"
