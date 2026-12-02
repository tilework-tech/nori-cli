# usage: bash run-direct.sh NAME PROGRAM_STATUS(true|false) ANIMATIONS(true|false) [wrapper argv...]
# Runs published nori with the synthetic agent in a real PTY (optionally under
# a wrapper such as screen or tmux) and records $WORK/runs/NAME.jsonl.
set -eu
here=$(cd "$(dirname "$0")" && pwd); name=$1 ps=$2 anim=$3; shift 3
WORK=${WORK:-/tmp/coder-title-work}; mkdir -p "$WORK/runs" "$WORK/proj/harbor-ledger"
nh=$(mktemp -d)
sed -e "s/@PS@/$ps/" -e "s/@ANIM@/$anim/" -e "s#@HERE@/synth-agent.mjs#$here/synth-agent.mjs#" \
    -e "s#@HERE@/proj/harbor-ledger#$WORK/proj/harbor-ledger#" "$here/config.toml.tmpl" > "$nh/config.toml"
NORI=${NORI:?set NORI to the nori binary, e.g. node_modules/nori-ai-cli/vendor/x86_64-unknown-linux-musl/nori/nori}
cd "$WORK/proj/harbor-ledger"
env -i HOME="$nh" PATH="/usr/local/bin:/usr/bin:/bin" TERM=xterm-256color LANG=C.UTF-8 \
  NORI_HOME="$nh" NORI_NO_ANALYTICS=1 SCREENDIR="${SCREENDIR:-/tmp/screens}" SYSSCREENRC="${SYSSCREENRC:-/nonexistent}" \
  python3 -I "$here/record.py" "$WORK/runs/$name.jsonl" 100 30 -- "$@" "$NORI"
