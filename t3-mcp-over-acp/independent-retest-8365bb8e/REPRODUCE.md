# Reproduce the isolated retest

Start here on `nori/pr-proofs` with the sibling proof directories intact. Use Linux x86_64, Bash, GNU sed and patch, Python 3, jq, Bun 1.4.2 and Node 22.20.0. The current Sessions checkout needs its frozen broker dependencies and the previous commit in Git. Use the [prior binary versions](../independent-retest-a28d154a/versions.txt) for Nori, Codex, Claude and both adapters. The tests use synthetic peers, isolated homes and a loopback model. Leave provider credentials out.

## Prepare both revisions

Keep the scratch path short for Unix sockets. The two revisions share broker dependencies. The [diagnostic patch](../independent-retest-3da22136/null-safe.patch) lets the lifecycle fixture print a missing server list.

```bash
set -euo pipefail
O=$(pwd -P)
P=$(realpath ../independent-review)
R=$(realpath ../independent-retest-a28d154a)
T=$(realpath ../independent-retest-3da22136)
W="$HOME/org/workspace"
B="$W/sessions/broker/server"
A="$HOME/.nori/npm/cli-runtime"
N="$HOME/.local/bin/nori"
test "$(git -C "$B" rev-parse HEAD)" = 8365bb8ea3b96c91a26b35bca124b11821e3270a
mkdir -p "$W/.local"
D=$(mktemp -d "$W/.local/r4.XXXXXX")
cd "$D"
mkdir previous corrected home
git -C "$W/sessions" archive 3da221360b92a6b8335d39132bcbc9d973cc508d | tar xf - -C previous
OLD="$D/previous/broker/server"
ln -s "$B/node_modules" "$OLD/node_modules"
cp "$R"/{run.sh,cases.ts} corrected/
patch corrected/cases.ts < "$T/null-safe.patch"
```

## Compare lifecycle behavior

Keep each exit status and raw log locally. The [probes](probe.ts) count responses by request ID on each SDK stream. [Their launcher](probe.sh) takes the broker under test first and the fixed current fixture second. [Fresh load](fresh.sh) changes alpha to beta during adoption, retries at idle, releases the conversation and loads it again.

```bash
set +e
record_case() {
  local name=$1
  shift
  "$@" > "$D/$name.log" 2>&1
  printf '%s %s\n' "$name" "$?" | tee -a "$D/results"
}
for version in previous current; do
  b=$B
  if test "$version" = previous; then b=$OLD; fi
  record_case "$version-edge" bash "$T/edge.sh" "$b"
  record_case "$version-adoption" bash "$T/adoption-routes.sh" "$b"
  record_case "$version-cases" bash corrected/run.sh "$b"
  record_case "$version-final" bash "$O/probe.sh" "$b" "$B"
  record_case "$version-fresh" bash "$O/fresh.sh" "$b"
done
for repeat in 2 3; do
  record_case "current$repeat-final" bash "$O/probe.sh" "$B" "$B"
done
```

## Current revision only

```bash
(cd "$B" && record_case pinned env -i PATH="$PATH" HOME="$D/home" NORI_ORG=local \
  bun test --max-concurrency 1 ./test/features/acp-middleman/mcp-over-acp.test.ts \
  ./test/fleet/acp-bridge-mcp-over-acp.test.ts)
record_case sdk env STRICT=1 PEER='' bash "$P/run-cases.sh" "$B"
record_case bridge bash "$R/bridge.sh" "$B"
record_case deadline bash "$T/deadline.sh" "$B"
for late in '' 1; do
  for agent in codex claude; do
    record_case "combined-$agent$late" env ADAPTER="$agent" LATE="$late" \
      bash "$R/combined.sh" "$B" "$A" "$N"
  done
done
```

To repeat the [retry controls](controls.txt) at the broker's default 15-second confirmation deadline, remove the synthetic worker fixture's 300 ms override. Increase Bun's separate per-test limit to 40 seconds.

```bash
cd "$D"
cp "$O/probe.ts" .
sed -e "/^cat /i sed -i '/process.env.NORI_MCP_OVER_ACP_CONFIRM_MS = /d' \"\$file\"" \
    -e "s/--timeout 8000/--timeout 40000/" \
    -e "/^env -i /s/\$/ -t 'retry only A'/" "$O/probe.sh" > default.sh
record_case default bash default.sh "$B" "$B"
```

The [combined fixture](../independent-retest-a28d154a/combined.ts) runs direct and managed hosts. Empty `LATE` declares `t3-code` at creation. A first-prompt pass requires discovery, one `echo` call, the returned result in model input and `end_turn`. With `LATE=1`, inspect the attempts separately because the fixture also accepts two explicit refusals. Compare assertion failures and JSON traces with the [report](README.md) before interpreting a nonzero exit. This run excludes standalone adapter controls, Handroll and live T3 acceptance.
