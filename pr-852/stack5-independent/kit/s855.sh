#!/bin/bash
# usage: s855.sh <label> <outdir> <nori|nori-tui|attach> <case: reason|noreason>
T=${TUI_SCRIPTS:?path to tui-puppeteering-with-tmux}
K=$HOME/org/workspace/cli/.worktrees/s5v-kit
label=$1; out=$2; mode=$3; case=$4; S=p855-$label-$mode-$case; D=/tmp/s5v/$S
B=$HOME/org/workspace/cli/.worktrees/s5v-bins/$label
rm -rf $D $out; mkdir -p $D/home $D/project $out
proj=$(cd $D/project && pwd -P)
cat > $D/home/config.toml <<TOML
agent = "orbit"

[projects."$proj"]
trust_level = "trusted"

[[agents]]
name = "Orbit Synthetic"
slug = "orbit"

[agents.distribution.local]
command = "python3"
args = ["$K/refuse_agent.py"]
TOML
if [ "$case" = reason ]; then
  export REFUSE_MODEL='{"code":-32603,"message":"Internal error","data":{"details":"Orbit Swift is paused for this synthetic workspace until 09:00"}}'
  export REFUSE_EFFORT='{"code":-32000,"message":"High thought level needs the synthetic Pro plan"}'
else
  export REFUSE_MODEL='{"code":-32603,"message":"Internal error"}'
  export REFUSE_EFFORT='{"code":-32603,"message":""}'
fi
cap(){ $T/tui-capture $S > $out/$1.txt; $T/tui-capture $S -e > $out/$1.ansi; }
envs="REFUSE_MODEL='$REFUSE_MODEL' REFUSE_EFFORT='$REFUSE_EFFORT'"
$T/tui-stop $S >/dev/null 2>&1
if [ "$mode" = attach ]; then
  (export NORI_HOME=$D/home CODEX_HOME=$D/home NORI_NO_ANALYTICS=1 PATH=$B:$PATH; cd $D/project; timeout 30 $B/nori --agent orbit host --port 0 </dev/null > $out/host-start.log 2>&1)
  $T/tui-start $S "$K/run.sh $label $D nori --agent orbit attach" >/dev/null
  $T/tmux-isolated resize-window -t $S -x 100 -y 30
  $T/tui-assert $S "Sessions" 20 >/dev/null; sleep 0.5; $T/tui-send $S --keys Escape; sleep 0.5
  $T/tui-send $S "/new"; sleep 0.3; $T/tui-send $S --keys Enter
  $T/tui-assert $S "Orbit" 20 >/dev/null; sleep 1
else
  $T/tui-start $S "$envs $K/run.sh $label $D $mode" >/dev/null
  $T/tmux-isolated resize-window -t $S -x 100 -y 30
  $T/tui-assert $S "〉" 20 >/dev/null; sleep 0.8
fi
$T/tui-send $S "/model"; sleep 0.3; $T/tui-send $S --keys Enter
$T/tui-assert $S "Orbit Swift" 10 >/dev/null; sleep 0.4
$T/tui-send $S --keys Down; sleep 0.3; $T/tui-send $S --keys Enter; sleep 2
$T/tui-send $S "/config"; sleep 0.3; $T/tui-send $S --keys Enter
$T/tui-assert $S "Thought Level" 10 >/dev/null; sleep 0.4
$T/tui-send $S --keys Down; sleep 0.3; $T/tui-send $S --keys Enter; sleep 0.8
$T/tui-send $S --keys Down; sleep 0.3; $T/tui-send $S --keys Enter; sleep 2
cap 1-after-refusals
$T/tui-send $S "/model"; sleep 0.3; $T/tui-send $S --keys Enter; sleep 1.2
cap 2-model-picker-after
$T/tui-send $S --keys Escape; sleep 0.3
$T/tui-stop $S >/dev/null
if [ "$mode" = attach ]; then (export NORI_HOME=$D/home CODEX_HOME=$D/home PATH=$B:$PATH; cd $D/project; timeout 20 $B/nori --agent orbit host stop </dev/null >/dev/null 2>&1); fi
