#!/usr/bin/env bash
set -euo pipefail
here=$(dirname "$(realpath "$0")")
work=$(mktemp -d "$PWD/barrier.XXXXXX")
trap 'rm -rf "$work"' EXIT
ln -s "$here/../independent-retest-8365bb8e" "$work/independent-retest-8365bb8e"
mkdir "$work/probes"
cp "$here/extra.sh" "$work/probes/"
# Require an acknowledged round trip on the same worker stream after the
# queued frames, before changing holder. Use a separate, unused link.
python3 - "$here/extra.ts" > "$work/probes/extra.ts" <<'PY'
import sys
s=open(sys.argv[1]).read()
start=s.index('await Bun.sleep(100);')
end=s.index('const ids =',start)
print(s[:start]+"""const barrier = await workerRequest(w, "mcp/connect", {
  serverId: [...w.links.keys()][0],
});
expect(barrier.connectionId).not.toBe(link);
await workerRequest(w, "mcp/disconnect", {connectionId: barrier.connectionId});
""" + s[end:])
PY
bash "$work/probes/extra.sh" "$@"
