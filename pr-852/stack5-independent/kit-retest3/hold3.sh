#!/bin/bash
# usage: hold3.sh <label> <corpus> <outdir>: screen + scrollback at 2, 4 and 6 s into a stream
T=/home/sprite/org/workspace/.claude/skills/tui-puppeteering-with-tmux
K=$HOME/org/workspace/cli/.worktrees/s5v-kit
label=$1; corpus=$2; out=$3; S=ph3-$label-$(basename $corpus .md); D=/tmp/s5v/$S
rm -rf $D $out; mkdir -p $D $out
$T/tui-stop $S >/dev/null 2>&1
$T/tui-start $S "MOCK_AGENT_RESPONSE=\"\$(cat $corpus)\" MOCK_AGENT_RESPONSE_CHUNK_CHARS=16 MOCK_AGENT_RESPONSE_CHUNK_DELAY_MS=1 $K/run.sh $label $D nori" >/dev/null
$T/tmux-isolated resize-window -t $S -x 100 -y 40
$T/tui-assert $S "〉" 20 >/dev/null; sleep 1
$T/tui-send $S "notes please"; sleep 0.3; $T/tui-send $S --keys Enter; sleep 0.5; $T/tui-capture $S | grep -q "Enter send" && $T/tui-send $S --keys Enter
t0=$(date +%s.%N)
line="$label $(basename $corpus .md):"
for t in 2 4 6; do
  while python3 -c "import sys,time; sys.exit(0 if time.time()-$t0 < $t else 1)"; do sleep 0.05; done
  $T/tui-capture $S > $out/t${t}-screen.txt; $T/tui-capture $S -e > $out/t${t}-screen.ansi; $T/tui-capture $S -S 5000 > $out/t${t}-scrollback.txt
  all=$(grep -cE 'synthetic reply' $out/t${t}-scrollback.txt); scr=$(grep -cE 'synthetic reply' $out/t${t}-screen.txt)
  line="$line | t=${t}s history=$((all-scr)) screen=$scr last=$(grep -oE 'synthetic reply [0-9]+' $out/t${t}-scrollback.txt | tail -1 | grep -oE '[0-9]+$')"
done
$T/tui-stop $S >/dev/null
echo "$line"
