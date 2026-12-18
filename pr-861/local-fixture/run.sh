#!/usr/bin/env bash
# Replay: run.sh <nori> <nori-handroll> <unset|acp|legacy> <out dir> [mcp]
# Real `nori cloud` from an ordinary folder against a loopback fake broker.
# Synthetic only: synthetic token, temp HOME, proxies pointed at a dead port.
# `mcp` adds one stdio MCP server to the CLI config, turns on the broker's
# mirror of the deployed MCP check, and starts a new session from the picker.
set -euo pipefail
NORI=$(realpath "$1"); HR=$(realpath "$2"); TRANSPORT=$3; R=$(realpath -m "$4"); MCP=${5:-}
HERE=$(cd "$(dirname "$0")" && pwd)
rm -rf "$R"; mkdir -p "$R/home/.nori/cli" "$R/ordinary-folder"
echo '{"auth":{"idToken":"synthetic-token-alice","idTokenExpiresAt":4102444800000}}' > "$R/home/.nori-config.json"
if [ -n "$MCP" ]; then
  printf '[mcp_servers.synthetic]\ncommand = "true"\n' > "$R/home/.nori/cli/config.toml"
  export MIRROR_MCP_CHECK=1
fi
python3 -I "$HERE/broker.py" "$R/port" "$R/wire.jsonl" > "$R/broker.log" 2>&1 & BROKER=$!
T="tmux -S $R/tmux.sock -f /dev/null"
trap '$T kill-server 2>/dev/null || true; kill $BROKER 2>/dev/null || true' EXIT
for _ in $(seq 50); do [ -s "$R/port" ] && break; sleep 0.1; done
PORT=$(cat "$R/port")
SEL=""; [ "$TRANSPORT" != unset ] && SEL="NORI_CLOUD_TRANSPORT=$TRANSPORT"
$T new-session -d -s t -x 140 -y 40 "cd $R/ordinary-folder && exec /usr/bin/env -i HOME=$R/home PATH=/usr/local/bin:/usr/bin:/bin LANG=C.UTF-8 TERM=xterm-256color NORI_SESSIONS_URL=http://127.0.0.1:$PORT NORI_HANDROLL_BIN=$HR $SEL NORI_NO_ANALYTICS=1 DO_NOT_TRACK=1 HTTPS_PROXY=http://127.0.0.1:1 HTTP_PROXY=http://127.0.0.1:1 NO_PROXY=127.0.0.1,localhost $NORI cloud --skip-welcome"
sleep 8
keys() { $T send-keys -t t "$@"; sleep 0.4; }
snap() { $T capture-pane -p -t t | sed -e "s#$R#<run>#g" -e '/^ *$/d' > "$R/$1.txt"; }
snap 1-startup-picker
if [ -n "$MCP" ]; then
  keys Enter; sleep 5; snap 2-new-session
elif grep -q '"session/list"' "$R/wire.jsonl" 2>/dev/null; then
  keys /; $T send-keys -t t -l orchard; sleep 1; keys Enter; sleep 5; snap 2-selected
fi
pgrep -af nori-handroll | grep -c cloud-acp > "$R/handroll-children" || true
sed -i "s#$R#<run>#g" "$R"/*.jsonl 2>/dev/null || true
echo "done $TRANSPORT -> $R"
