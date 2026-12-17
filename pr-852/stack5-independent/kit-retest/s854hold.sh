#!/bin/bash
# usage: s854hold.sh <label> <corpus> <outdir>: capture screen + scrollback 3 s into a stream
T=/home/sprite/org/workspace/.claude/skills/tui-puppeteering-with-tmux
K=$HOME/org/workspace/cli/.worktrees/s5v-kit
label=$1; corpus=$2; out=$3; S=ph-$label-$(basename $corpus .md); D=/tmp/s5v/$S
rm -rf $D $out; mkdir -p $D $out
$T/tui-stop $S >/dev/null 2>&1
$T/tui-start $S "MOCK_AGENT_RESPONSE=\"\$(cat $corpus)\" MOCK_AGENT_RESPONSE_CHUNK_CHARS=16 MOCK_AGENT_RESPONSE_CHUNK_DELAY_MS=1 $K/run.sh $label $D nori" >/dev/null
$T/tmux-isolated resize-window -t $S -x 100 -y 40
$T/tui-assert $S "〉" 20 >/dev/null; sleep 1
$T/tui-send $S "notes please"; sleep 0.3; $T/tui-send $S --keys Enter; sleep 0.5; $T/tui-capture $S | grep -q "Enter send" && $T/tui-send $S --keys Enter
sleep 3
$T/tui-capture $S > $out/mid-screen.txt; $T/tui-capture $S -e > $out/mid-screen.ansi; $T/tui-capture $S -S 3000 > $out/mid-scrollback.txt
$T/tui-stop $S >/dev/null
echo "$label $(basename $corpus .md): history rows at 3 s=$(grep -cE 'synthetic reply' $out/mid-scrollback.txt) screen rows=$(grep -cE 'synthetic reply' $out/mid-screen.txt) last=$(grep -oE 'synthetic reply [0-9]+' $out/mid-scrollback.txt | tail -1)"
