#!/usr/bin/env bash
set -euo pipefail
here=$(dirname "$(realpath "$0")")
original="$here/../independent-retest-8365bb8e"
work=$(mktemp -d "$PWD/extra.XXXXXX")
trap 'rm -rf "$work"' EXIT
# Reuse the original harness, taps and helpers. The second shim can
# explicitly retire the first before answering session/resume.
sed '/^for (const restart of /,$d' "$original/probe.ts" > "$work/probe.ts"
cat "$here/extra.ts" >> "$work/probe.ts"
python3 - "$original/probe.sh" > "$work/probe.sh" <<'PY'
import sys
s=open(sys.argv[1]).read()
point="if (workerTraits.exitFirst && server === given[0])"
assert s.count(point)==1
print(s.replace(point,"""if (workerTraits.exitAfterBoth && server === given[1]) {
          const first = given[0].serverId;
          await workerRequest(worker, 'mcp/disconnect', {connectionId:worker.links.get(first)});
          worker.links.delete(first);
        }
        """+point))
PY
bash "$work/probe.sh" "$@"
