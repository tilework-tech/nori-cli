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
# Extend only the scripted peer and temporary fixture, leaving the product untouched.
sed -i '
/^    clientInfo: { name: .synthetic-t3/i\    ...(args.durable ? { _meta: {"nori/durablePrompts":true} } : {}),
s/await startServers(params.mcpServers);/if (!workerTraits.silent) await startServers(params.mcpServers);/
s/loadSession: true/loadSession: !workerTraits.fixed/
s/sessionCapabilities: { resume: {} }/sessionCapabilities: workerTraits.fixed ? {} : { resume: {} }/
' "$file"
cat "$proof/cases.ts" >> "$file"
env -i HOME="$scratch/home" PATH="$PATH" NORI_ORG=local bun test --timeout 8000 --max-concurrency 1 "./$file" "${@:2}"
