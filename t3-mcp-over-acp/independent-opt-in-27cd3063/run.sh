#!/usr/bin/env bash
set -euo pipefail
root=$(realpath "$1")
here=$(dirname "$(realpath "$0")")
peer=$(realpath "$2")
scratch=$(mktemp -d "$PWD/check.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"
mkdir -p home tmp test/features/acp-middleman
ln -s "$root"/{node_modules,src,tsconfig.json} .
ln -s "$root/test/fixtures" test/fixtures
f=test/features/acp-middleman/supplier.test.ts
sed "/^describe('MCP-over-ACP capability'/,\$d" "$root/test/features/acp-middleman/mcp-over-acp.test.ts" > "$f"
cat "$here/supplier.ts" >>"$f"
env -i PATH="$PATH" HOME="$scratch/home" TMPDIR="$scratch/tmp" NORI_ORG=local PEER="$peer" MODE="$3" bun test --max-concurrency 1 "./$f"
