#!/bin/bash
# usage: s854.sh <label> <outdir> <cols> <chunk_chars> [corpus]
T=/home/sprite/org/workspace/.claude/skills/tui-puppeteering-with-tmux
K=$HOME/org/workspace/cli/.worktrees/s5v-kit
label=$1; out=$2; cols=$3; chunk=$4; corpus=${5:-$K/md-corpus.md}; S=p854-$label-$cols-$chunk; D=/tmp/s5v/$S
rm -rf $D $out; mkdir -p $D $out
cap(){ $T/tui-capture $S > $out/$1.txt; $T/tui-capture $S -e > $out/$1.ansi; }
$T/tui-stop $S >/dev/null 2>&1
$T/tui-start $S "MOCK_AGENT_RESPONSE=\"\$(cat $corpus)\" MOCK_AGENT_RESPONSE_CHUNK_CHARS=$chunk MOCK_AGENT_RESPONSE_CHUNK_DELAY_MS=40 $K/run.sh $label $D nori" >/dev/null
$T/tmux-isolated resize-window -t $S -x $cols -y 60
$T/tui-assert $S "〉" 20 >/dev/null || { $T/tui-capture $S; $T/tui-stop $S; exit 1; }
sleep 0.5; $T/tui-send $S "notes please"; sleep 0.3; $T/tui-send $S --keys Enter
$T/tui-assert $S "esc to interrupt" 10 >/dev/null 2>&1
sleep 2; cap 1-mid-stream
for i in $(seq 1 240); do scr=$($T/tui-capture $S); echo "$scr" | grep -qE "\([0-9]+s" || { echo "$scr" | grep -q "Done\." && break; }; sleep 0.5; done
sleep 1; cap 2-final-screen
$T/tui-capture $S -S 600 > $out/3-scrollback.txt; $T/tui-capture $S -e -S 600 > $out/3-scrollback.ansi
$T/tui-send $S --keys C-t; sleep 1.5; cap 4-transcript-overlay
$T/tui-stop $S >/dev/null
