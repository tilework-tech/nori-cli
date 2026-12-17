# Reproduce the synthetic retest

Run on Linux x86_64 with Bash, GNU sed, Python 3, jq, Bun 1.4.2 and Node 22.20.0. Use Sessions `a28d154a441013e97e77fcdf449712006f97fbb9` with its frozen `broker/server/node_modules`. The registry comparison uses monorepo `cfe94878496253aa9c6ff73d18d104a22577bd37`. The scripts assemble test files from the pinned fixture sources in disposable directories.

## Inputs

Start in this directory on `nori/pr-proofs`. Set absolute paths for the Sessions checkout, worker CLI runtime, executable Nori CLI and extracted Handroll release. The runtime must contain codex-acp 2.14.1, Codex 0.177.3, claude-agent-acp 0.102.0 and Claude Code 2.1.321. Use Nori 0.30.0-next.3 and Handroll 0.86.1-next.1. The [original proof](../independent-review/README.md#reproducing-the-evidence) gives the archive checksum.

```bash
R=$(pwd -P)
P=$(realpath ../independent-review)
B="$HOME/org/workspace/sessions/broker/server"
A="$HOME/.nori/npm/cli-runtime"
N="$HOME/.local/bin/nori"
H="$HOME/org/workspace/.local/independent/next/nori-handroll"
git -C "$B" rev-parse HEAD
"$N" --version
"$A/node_modules/.bin/codex" --version
"$A/node_modules/.bin/claude" --version
"$H" --version
mkdir -p "$HOME/org/workspace/.local"
D=$(mktemp -d "$HOME/org/workspace/.local/acp.XXXXXX")
mkdir "$D/home"
cd "$D"
```

## Run each check independently

Keep the scratch path short for Unix sockets. Run without shell fail-fast so a failing assertion leaves the remaining checks available. Retain each exit status and JSON output. The [report](README.md) identifies expected failures on this pin.

```bash
(cd "$B" && env -i PATH="$PATH" HOME="$D/home" NORI_ORG=local \
  bun test --max-concurrency 1 \
  ./test/features/acp-middleman/mcp-over-acp.test.ts \
  ./test/fleet/acp-bridge-mcp-over-acp.test.ts)

STRICT=1 PEER='' bash "$P/run-cases.sh" "$B"
STRICT=1 PEER="$H" bash "$P/run-cases.sh" "$B"
bash "$R/run.sh" "$B"
bash "$R/adoption.sh" "$B"
bash "$R/bridge.sh" "$B"

for agent in codex claude; do
  for late in '' 1; do
    ADAPTER="$agent" LATE="$late" STRICT='' bun "$R/adapter.ts" "$B" "$A" "$N"
    ADAPTER="$agent" LATE="$late" bash "$R/combined.sh" "$B" "$A" "$N"
  done
done
```

## Read the traces

- [Original cases](../independent-review/run-cases.sh) exercise loopback `/acp` with synthetic authentication. Only the wire case goes through Handroll when `PEER` is set. The other cases use SDK connections.
- [Lifecycle cases](run.sh) exercise the middleman with scripted machines. [Adoption](adoption.sh) replaces the middleman during a pending turn. [Bridge](bridge.sh) uses the real bridge and shim with a scripted harness and a replacement WebSocket.
- [Adapter controls](adapter.ts) launch both direct and managed hosts against a loopback model and synthetic MCP peer. [Combined checks](combined.sh) add the broker middleman and its ACP client over in-memory streams. They reuse the real tunnel rewrite, Unix socket and shim. The synthetic model handles Codex's structured review only for the inert `t3-code.echo({})` action.
- Empty `LATE` declares tools at creation. `LATE=1` adds them after creation. The combined test retries a refused attachment once with the owner still connected. The isolated late Codex control is diagnostic. Check for one `tools/call` and `returned: true` in the model trace to establish a completed round trip.

This setup requires no provider credentials, deployed broker, live machine allocation or running T3 application. It covers separate synthetic paths and leaves live acceptance open.
