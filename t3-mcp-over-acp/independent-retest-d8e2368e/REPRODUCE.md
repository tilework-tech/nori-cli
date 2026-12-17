# Reproduce the isolated handoff checks

Start in this proof directory with the sibling fixtures intact. Use Linux, Bash, GNU sed, Python 3, Bun 1.4.2 and Node 22.20.0. The Sessions checkout supplies the unchanged synthetic peer fixture and installed dependencies (ACP SDK 1.5.0). Both broker revisions come from Git archives. Keep the scratch path short for Unix sockets. Use no real credentials or local environment files.

The first-prompt runs use a loopback model and the installed Codex and Claude runtimes. The Nori executable and adapter entry points match the [archived checksums](../independent-retest-a28d154a/versions.txt).

```bash
set -eo pipefail
D=$(pwd -P)
P=$(realpath ..)
OLD=$P/independent-retest-9f52604b
O=$P/independent-retest-8365bb8e
M=$P/independent-retest-a28d154a
W=$HOME/org/workspace
S=$W/sessions
H=$S/broker/server
F=test/features/acp-middleman/mcp-over-acp.test.ts
A=$HOME/.nori/npm/cli-runtime
N=$HOME/.local/bin/nori
test "$(git -C "$S" rev-parse HEAD)" = 8365bb8ea3b96c91a26b35bca124b11821e3270a
echo "c0b2b40598e39b6daa49304ad54c98116e8e8d87c23bb51c6b108b3fda9a9e8b  $H/$F" | sha256sum -c -
mkdir -p "$W/.local"
R=$(mktemp -d "$W/.local/r6.XXXXXX")
cd "$R"
mkdir prev new home
git -C "$S" archive 9f52604b30d7bdf2ae91c7f59f30de53f204bf72 | tar xf - -C prev
git -C "$S" archive d8e2368eebf638c0fda1e87158dac0105521c4af | tar xf - -C new
V=$R/prev/broker/server
B=$R/new/broker/server
for dir in "$V" "$B"; do ln -s "$H/node_modules" "$dir/node_modules"; done
record_case() {
  local name=$1 rc=0
  shift
  "$@" > "$R/$name.log" 2>&1 || rc=$?
  printf '%s %s\n' "$name" "$rc" | tee -a "$R/results"
}
record_case baseline bash "$OLD/barrier.sh" "$V" "$H"
for n in 1 2 3; do record_case "barrier$n" bash "$OLD/barrier.sh" "$B" "$H"; done
record_case original bash "$OLD/extra.sh" "$B" "$H"
record_case lifecycle bash "$O/probe.sh" "$B" "$H"
(cd "$B" && record_case pinned env -i PATH="$PATH" HOME="$R/home" NORI_ORG=local \
  bun test --max-concurrency 1 "./$F" ./test/fleet/acp-bridge-mcp-over-acp.test.ts)
record_case sdk env STRICT=1 PEER='' bash "$P/independent-review/run-cases.sh" "$B"
record_case bridge bash "$M/bridge.sh" "$B"
for agent in codex claude; do
  record_case "$agent" env ADAPTER="$agent" LATE='' bash "$M/combined.sh" "$B" "$A" "$N"
done
for n in 1 2 3; do record_case "combined$n" bash "$D/check.sh" "$B" "$H"; done
record_case combinedPrev bash "$D/check.sh" "$V" "$H"
mkdir -p long/fixture
ln -s "$O" long/independent-retest-8365bb8e
cp "$D/check.sh" long/fixture/
sed 's/await Bun.sleep(100);/await Bun.sleep(1500);/g' "$D/check.ts" > long/fixture/check.ts
record_case extendedWait bash "$R/long/fixture/check.sh" "$B" "$H"
```

## Expected exits

Inspect the JSON observations and Bun assertions in each log. The wrapper records each exit code in `results` and continues.

| Run | Exit | Bun result per run |
|---|---|---|
| baseline | 1 | 6 passed, 4 failed |
| combined1–3, extendedWait | 1 | 9 passed, 5 failed |
| combinedPrev | 1 | 5 passed, 9 failed |
| All others | 0 | All selected cases passed |

[check.sh](check.sh) combines the original SDK stream taps with [check.ts](check.ts). The hub cases call public routing methods directly. They control the timing of the takeover within a JavaScript turn and do not establish how separate network streams are scheduled.
