#!/bin/bash
# usage: s852.sh <label> <outdir> <mode: close|ctrll>
T=${TUI_SCRIPTS:?path to tui-puppeteering-with-tmux}
K=$HOME/org/workspace/cli/.worktrees/s5v-kit
label=$1; out=$2; mode=$3; S=p852-$label-$mode
rm -rf /tmp/s5v/$S $out; mkdir -p /tmp/s5v/$S $out
$T/tui-stop $S >/dev/null 2>&1
cap(){ $T/tui-capture $S > $out/$1.txt; $T/tui-capture $S -e > $out/$1.ansi; }
$T/tui-start $S "MOCK_AGENT_RESPONSE=\"\$(cat $K/resp-rows.txt)\" MOCK_AGENT_RESPONSE_CHUNK_CHARS=6 MOCK_AGENT_RESPONSE_CHUNK_DELAY_MS=250 $K/run.sh $label /tmp/s5v/$S nori" >/dev/null
$T/tmux-isolated resize-window -t $S -x 80 -y 24
$T/tui-assert $S "〉" 20 >/dev/null || { $T/tui-capture $S; exit 1; }
sleep 0.5
$T/tui-send $S "show synthetic rows"; sleep 0.3; $T/tui-send $S --keys Enter
$T/tui-assert $S "synthetic row 18" 30 >/dev/null || { echo no-row18; $T/tui-capture $S; }
if [ "$mode" = idle ]; then for i in $(seq 1 60); do $T/tui-capture $S | grep -q "esc to interrupt" || break; sleep 0.5; done; sleep 1; fi
cap 1-before-popup
$T/tui-send $S "/"; $T/tui-assert $S "/approvals" 5 >/dev/null; sleep 0.4
cap 2-popup-open
if [ "$mode" = ctrll ]; then
  $T/tui-send $S --keys C-l; sleep 1.2; cap 3a-after-ctrl-l-1
  $T/tui-send $S --keys C-l; sleep 1.2; cap 3b-after-ctrl-l-2
fi
sleep 1.5
$T/tui-send $S --keys Escape; sleep 0.3; $T/tui-send $S --keys BSpace; sleep 0.5
cap 4-popup-closed
$T/tui-assert $S -E "esc to interrupt" 1 >/dev/null && echo "still-streaming-at-close=yes" > $out/notes.txt || echo "still-streaming-at-close=no" > $out/notes.txt
# wait for end of stream
for i in $(seq 1 60); do $T/tui-capture $S | grep -q "esc to interrupt" || break; sleep 0.5; done
sleep 1
cap 5-final-screen
$T/tui-capture $S -S 400 > $out/6-final-with-scrollback.txt
$T/tui-stop $S >/dev/null
echo $S
