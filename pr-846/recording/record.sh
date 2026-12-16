#!/bin/bash
# Record the README chat: nori 0.32.1 + sample agent, asciinema inside tmux.
set -euo pipefail
R=$(cd "$(dirname "$0")" && pwd)
COLS=${COLS:-80}
ROWS=${ROWS:-22}
CAST=${1:-$R/out/raw.cast}
mkdir -p "$R/out"
rm -f "$R/go" "$CAST" "$R/home/.nori-home/history.jsonl"
rm -rf "$R/home/.nori-home/sessions" "$R/home/.nori-home/transcripts" "$R/home/.nori-home/log"
echo '{"launches":0,"star_invitation_dismissed":false,"tips_shown":[]}' > "$R/home/.nori-home/notices.json"
T="tmux -L rec"
$T kill-server 2>/dev/null || true
sleep 0.5
$T -f /dev/null new-session -d -s t -x "$COLS" -y "$ROWS" \
  "$R/venv/bin/asciinema rec -q --overwrite -c $R/run-nori.sh $CAST; sleep 5"
$T set -g window-style 'bg=#171b21'
$T set -g status off
$T set -g escape-time 0

type_text() {
  local text=$1 i
  for ((i = 0; i < ${#text}; i++)); do
    $T send-keys -t t -l -- "${text:i:1}"
    sleep 0.07
  done
}

sleep 3.0
type_text "Rewrite the project in Rust"
sleep 0.8
$T send-keys -t t Enter
sleep 1.8
type_text "So what is the JavaScript for?"
sleep 0.8
$T send-keys -t t Tab
sleep 3.0
touch "$R/go"
sleep 9.0
$T send-keys -t t C-c
sleep 0.4
$T send-keys -t t C-c
sleep 2
$T kill-server 2>/dev/null || true
echo "$CAST"
