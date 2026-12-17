# Reproduce the isolated comparison

Run from this evidence directory on Linux with the sibling proof directories intact. Use a clean Sessions checkout at `8365bb8ea3b96c91a26b35bca124b11821e3270a` containing the Git object for the new head, frozen broker dependencies and no local environment files. Both commits share dependencies. The new source is an unmodified Git archive. Keep the scratch path short for Unix sockets. The launchers strip inherited environment variables for the tests, use temporary homes and run with synthetic identities, local transports and a loopback model.

Bun 1.4.2, Node 22.20.0, broker ACP SDK 1.5.0, Nori CLI 0.30.0-next.3, codex-acp 2.14.1 with codex-cli 0.177.3, claude-agent-acp 0.102.0 with Claude Code 2.1.321. The Nori binary and both adapter entry files matched the [previous checksums](../independent-retest-a28d154a/versions.txt). Use Bash, GNU sed, Python 3 and the installed runtime containing both adapters and their CLIs. Do not provide real credentials.

```bash
set -eo pipefail
P=$(pwd -P)
O=$(realpath ../independent-retest-8365bb8e)
R=$(realpath ../independent-retest-a28d154a)
S=$(realpath ..)
W=$HOME/org/workspace
OLD=$W/sessions/broker/server
F=test/features/acp-middleman/mcp-over-acp.test.ts
A=$HOME/.nori/npm/cli-runtime
N=$HOME/.local/bin/nori
test "$(git -C "$OLD" rev-parse HEAD)" = 8365bb8ea3b96c91a26b35bca124b11821e3270a
mkdir -p "$W/.local"
D=$(mktemp -d "$W/.local/r5.XXXXXX")
cd "$D"
mkdir new home
git -C "$W/sessions" archive 9f52604b30d7bdf2ae91c7f59f30de53f204bf72 | tar xf - -C new
B=$D/new/broker/server
ln -s "$OLD/node_modules" "$B/node_modules"
sha256sum "$OLD/$F" "$B/$F" "$O"/probe.{sh,ts}
record_case() {
  local name=$1
  shift
  local rc=0
  "$@" > "$D/$name.log" 2>&1 || rc=$?
  printf '%s %s\n' "$name" "$rc" | tee -a "$D/results"
}
record_case previous bash "$O/probe.sh" "$OLD" "$OLD"
record_case currentNative bash "$O/probe.sh" "$B" "$B"
record_case current bash "$O/probe.sh" "$B" "$OLD"
record_case old-final bash "$P/extra.sh" "$OLD" "$OLD"
for n in 1 2 3; do
  record_case "new-final$n" bash "$P/extra.sh" "$B" "$OLD"
done
record_case barrier bash "$P/barrier.sh" "$B" "$OLD"
(cd "$B" && record_case pinned env -i PATH="$PATH" HOME="$D/home" NORI_ORG=local \
  bun test --max-concurrency 1 "./$F" ./test/fleet/acp-bridge-mcp-over-acp.test.ts)
record_case sdk env STRICT=1 PEER='' bash "$S/independent-review/run-cases.sh" "$B"
record_case bridge bash "$R/bridge.sh" "$B"
for agent in codex claude; do
  record_case "$agent" env ADAPTER="$agent" LATE='' bash "$R/combined.sh" "$B" "$A" "$N"
done
```

To repeat the 15-second retry controls, use the [original instructions](../independent-retest-8365bb8e/REPRODUCE.md) to generate `default.sh` from the old launcher in this same scratch directory. Keep `O` pointing at the original probe and use `record_case default bash default.sh "$B" "$OLD"` so the synthetic worker comes from the old revision.

## Expected output

Inspect JSON traces and failed assertions in each log. The scripts return status 1 for the previous four regressions, the old and current extended failures, and the barrier run. The native launcher compatibility check exits 1 during Python setup before Bun runs. All other invocations exit 0. The submitted text files strip temporary path prefixes and trailing spaces. The JSON rows retain original synthetic values.

SHA-256 of the inputs, in command order

```text
c0b2b40598e39b6daa49304ad54c98116e8e8d87c23bb51c6b108b3fda9a9e8b  original fixture
6f2368d774a17fc09946d92950141b00063391a02114d6106f5d6265b138414e  new fixture
02806a38020b9bd0796e5140755805046884217ea2393b7c37071d2b22d1190a  probe.sh
f86aaa0b26faaed883067b612fdc6196dfd8c0bf6d45714b83bb196d3e62cea3  probe.ts
```
