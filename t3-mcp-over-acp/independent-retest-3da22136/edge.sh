#!/usr/bin/env bash
set -euo pipefail
here=$(dirname "$(realpath "$0")")
base=$here/../independent-retest-a28d154a
tmp=$(mktemp -d "$PWD/more.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
cp "$base"/{run.sh,cases.ts} "$tmp/"
patch "$tmp/cases.ts" <"$here/null-safe.patch"
cat "$here/edge.ts" >> "$tmp/cases.ts"
# Control the two synthetic peers only, including when each returns its answer.
python3 - "$tmp/run.sh" <<'PY'
import sys
p=sys.argv[1]
s=open(p).read()
i=s.index('cat "$proof/cases.ts"')
s=s[:i]+"""sed -i '
/connections += 1;/a\      if (args.hold && connections === 1) return args.hold;
 /return { roots:/i\        if (workerTraits.roots) return workerTraits.roots;
 /for (const server of (mcpServers/i\      if (workerTraits.partial) mcpServers = mcpServers?.slice(0, 1);
 s/\.onNotification(.session\/update., () => {})/.onNotification("session\\/update", ({ params }) => args.update?.(params.update))/
' "$file"
"""+s[i:]
open(p,'w').write(s)
PY
bash "$tmp/run.sh" "$1" -t 'additional:'
