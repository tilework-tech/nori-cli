#!/usr/bin/env bash
# Replay: run.sh <nori binary> <nori-handroll binary> <cloud|local> <out dir>
# Synthetic only: loopback broker, synthetic token, temp HOME, proxies pointed at a dead port.
set -euo pipefail
NORI=$(realpath "$1"); HR=$(realpath "$2"); MODE=$3; R=$(realpath -m "$4")
HERE=$(cd "$(dirname "$0")" && pwd)
rm -rf "$R"; mkdir -p "$R/home" "$R/local-checkout-xyz" "$R/second-dir-qrs"
echo '{"auth":{"idToken":"synthetic-token-alice","idTokenExpiresAt":4102444800000}}' > "$R/home/.nori-config.json"
python3 -I "$HERE/broker.py" "$R/port" "$R/wire.jsonl" > "$R/broker.log" 2>&1 & BROKER=$!
T="tmux -S $R/tmux.sock -f /dev/null"
trap '$T kill-server 2>/dev/null || true; kill $BROKER 2>/dev/null || true' EXIT
for _ in $(seq 50); do [ -s "$R/port" ] && break; sleep 0.1; done
PORT=$(cat "$R/port")
ARGS="cloud"
if [ "$MODE" = local ]; then
  mkdir -p "$R/home/.nori/cli"
  cat > "$R/home/.nori/cli/config.toml" <<EOF
agent = "syn-local"
[[agents]]
name = "Synthetic Local"
slug = "syn-local"
[agents.distribution.local]
command = "python3"
args = ["-I", "$HERE/local_agent.py", "$R/local-wire.jsonl"]
[agents.distribution.local.env]
LOCAL_AGENT_HOME_CWD = "$R/local-checkout-xyz"
EOF
  ARGS="--agent syn-local"
fi
launch() { # $1 = local dir
  $T new-session -d -s t -x 140 -y 40 "cd $1 && exec /usr/bin/env -i HOME=$R/home PATH=/usr/local/bin:/usr/bin:/bin LANG=C.UTF-8 TERM=xterm-256color NORI_SESSIONS_URL=http://127.0.0.1:$PORT NORI_HANDROLL_BIN=$HR NORI_CLOUD_TRANSPORT=acp NORI_NO_ANALYTICS=1 DO_NOT_TRACK=1 HTTPS_PROXY=http://127.0.0.1:1 HTTP_PROXY=http://127.0.0.1:1 NO_PROXY=127.0.0.1,localhost $NORI $ARGS --skip-welcome --skip-trust-directory"
  sleep 8
}
keys() { $T send-keys -t t "$@"; sleep 0.4; }
line() { $T send-keys -t t -l "$1"; sleep 0.3; $T send-keys -t t Enter; sleep "${2:-4}"; }
snap() { $T capture-pane -p -t t | sed -e "s#$R#<run>#g" -e "s#/[^ ]*…/[^ ]*/\(local-checkout-xyz\|second-dir-qrs\)#<run>/\1#g" -e '/^ *$/d' > "$R/$1.txt"; }

launch "$R/local-checkout-xyz"
if [ "$MODE" = cloud ]; then
  snap 1-startup-picker
  keys /; $T send-keys -t t -l orchard; sleep 1; keys Enter; sleep 5; snap 2-selected
  if grep -q 'tr-syn-target' "$R/wire.jsonl"; then
    line 'synthetic follow-up'; line /resume; snap 3-active-resume-picker; keys Escape
    line /quit 3; $T kill-server || true
    launch "$R/second-dir-qrs"
    keys /; $T send-keys -t t -l orchard; sleep 1; keys Enter; sleep 5; snap 4-second-dir-selected
    keys Escape; line /close 4; snap 5-after-close
  fi
else
  line /resume; snap 1-local-resume-picker
fi
sed -i "s#$R#<run>#g" "$R"/*.jsonl
echo "done $MODE -> $R"
