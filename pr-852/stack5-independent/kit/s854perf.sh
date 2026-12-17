#!/bin/bash
# usage: s854perf.sh <label> <corpus> <outfile>
T=${TUI_SCRIPTS:?path to tui-puppeteering-with-tmux}
K=$HOME/org/workspace/cli/.worktrees/s5v-kit
label=$1; corpus=$2; outf=$3; S=pf-$label-$(basename $corpus .md); D=/tmp/s5v/$S
rm -rf $D; mkdir -p $D
$T/tui-stop $S >/dev/null 2>&1
$T/tui-start $S "MOCK_AGENT_RESPONSE=\"\$(cat $corpus)\" MOCK_AGENT_RESPONSE_CHUNK_CHARS=16 MOCK_AGENT_RESPONSE_CHUNK_DELAY_MS=1 $K/run.sh $label $D nori" >/dev/null
$T/tmux-isolated resize-window -t $S -x 100 -y 40
$T/tui-assert $S "〉" 20 >/dev/null; sleep 1
proj=$(cd $D/project && pwd -P); pid=""
for p in $(pgrep -x nori); do [ "$(readlink /proc/$p/cwd)" = "$proj" ] && pid=$p; done
cpu(){ awk '{print $14+$15}' /proc/$pid/stat; }
c0=$(cpu); $T/tui-send $S "go"; t0=$(date +%s.%N); $T/tui-send $S --keys Enter; sleep 0.5; $T/tui-capture $S | grep -q "Enter send" && $T/tui-send $S --keys Enter
for i in $(seq 1 6000); do scr=$($T/tui-capture $S); if echo "$scr" | grep -q "PERF-END" && ! echo "$scr" | grep -qE "\([0-9]+s"; then break; fi; sleep 0.1; done
t1=$(date +%s.%N); c1=$(cpu); hwm=$(awk '/VmHWM/{print $2}' /proc/$pid/status)
$T/tui-capture $S -S 3000 > $D/scrollback.txt
$T/tui-stop $S >/dev/null
tk=$(getconf CLK_TCK)
echo "$label $(basename $corpus .md) wall_s=$(python3 -c "print(round($t1-$t0,1))") nori_cpu_s=$(python3 -c "print(round(($c1-$c0)/$tk,2))") vmhwm_mb=$((hwm/1024)) rows=$(grep -cE 'synthetic|Synthetic' $D/scrollback.txt)" | tee -a $outf
